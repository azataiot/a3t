mod common;

use common::Sandbox;

fn text(out: &std::process::Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).to_string()
}

#[test]
fn a_server_gets_people_and_tokens() {
    let sb = Sandbox::new();
    let data = sb.root.join("server-data");
    let data = data.to_str().unwrap();
    let ag = |args: &[&str]| {
        let mut all = vec!["server", "--data", data];
        all.extend_from_slice(args);
        sb.az("host", &sb.root, &all)
    };
    let refused = ag(&["person", "list"]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("ag server init"));
    assert!(text(&ag(&["init"])).contains("ready"));
    assert!(text(&ag(&["init"])).contains("already set up"));

    let added = text(&ag(&["person", "add", "Ana", "--label", "mac"]));
    let token = added.lines().nth(1).unwrap();
    assert!(token.starts_with("agp_") && token.len() == 68, "{added}");
    assert!(!ag(&["person", "add", "ana"]).status.success());
    assert!(text(&ag(&["person", "list"])).starts_with("Ana\tsince "));

    let second = text(&ag(&["token", "add", "Ana"]));
    assert_ne!(second.lines().nth(1).unwrap(), token);
    let tokens = text(&ag(&["token", "list"]));
    assert_eq!(tokens.lines().count(), 2, "{tokens}");
    assert!(
        !tokens.contains(token),
        "a listed token never shows its secret"
    );
    assert!(tokens.contains("1\tAna\tperson\tlive\tmac"), "{tokens}");
    text(&ag(&["token", "revoke", "1"]));
    assert!(text(&ag(&["token", "list"])).contains("1\tAna\tperson\trevoked"));
    assert!(text(&ag(&["sessions"])).contains("no agent sessions"));

    let db = std::fs::read(std::path::Path::new(data).join("server.sqlite")).unwrap();
    assert!(
        !db.windows(token.len()).any(|w| w == token.as_bytes()),
        "the database keeps only digests"
    );
    text(&ag(&["person", "remove", "Ana"]));
    assert!(text(&ag(&["person", "list"])).contains("no people yet"));
}

struct Running {
    child: std::process::Child,
    base: String,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start(sb: &Sandbox, data: &str) -> Running {
    use std::io::BufRead;
    let mut child = sb
        .command(
            env!("CARGO_BIN_EXE_ag"),
            "host",
            &sb.root,
            &["server", "--data", data, "start", "--listen", "127.0.0.1:0"],
        )
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut line = String::new();
    std::io::BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let addr = line
        .trim()
        .strip_prefix("listening on ")
        .unwrap()
        .to_string();
    Running {
        child,
        base: format!("http://{addr}"),
    }
}

fn client() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .new_agent()
}

#[test]
fn the_server_answers_people_by_their_tokens_and_records_who_wrote() {
    let sb = Sandbox::new();
    let data_dir = sb.root.join("server-data");
    let data = data_dir.to_str().unwrap();
    let ag = |args: &[&str]| {
        let mut all = vec!["server", "--data", data];
        all.extend_from_slice(args);
        sb.az("host", &sb.root, &all)
    };
    text(&ag(&["init"]));
    let added = text(&ag(&["person", "add", "Ana"]));
    let token = added.lines().nth(1).unwrap().to_string();
    let doc = data_dir.join("projects/demo/docs/plan/index.md");
    std::fs::create_dir_all(doc.parent().unwrap()).unwrap();
    std::fs::write(
        &doc,
        "---\ntitle: Plan\ntype: plan\nstatus: in-review\n---\n\nShip it.\n",
    )
    .unwrap();
    let server = start(&sb, data);
    let http = client();
    let url = |path: &str| format!("{}{path}", server.base);

    let anonymous = http.get(&url("/p/demo/docs/plan")).call().unwrap();
    assert_eq!(anonymous.status().as_u16(), 401);
    let wrong = http
        .get(&url("/api/v1/whoami"))
        .header("Authorization", "Bearer agp_0000")
        .call()
        .unwrap();
    assert_eq!(wrong.status().as_u16(), 401);

    let bearer = format!("Bearer {token}");
    let mut me = http
        .get(&url("/api/v1/whoami"))
        .header("Authorization", &bearer)
        .call()
        .unwrap();
    assert_eq!(me.status().as_u16(), 200);
    let me = me.body_mut().read_to_string().unwrap();
    assert!(me.contains("\"person\":\"Ana\""), "{me}");
    assert!(me.contains("\"actor\":\"Ana\""), "{me}");

    let login = http
        .get(&url(&format!("/p/demo/docs/plan?ag_token={token}")))
        .call()
        .unwrap();
    assert_eq!(login.status().as_u16(), 303);
    assert_eq!(
        login.headers().get("location").unwrap(),
        "/p/demo/docs/plan"
    );
    let cookie = login
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_string();
    assert!(cookie.starts_with("ag_session=agw_"), "{cookie}");
    assert!(
        !cookie.contains(&token),
        "the cookie is not the person's token"
    );
    let mut page = http
        .get(&url("/p/demo/docs/plan"))
        .header("Cookie", &cookie)
        .call()
        .unwrap();
    assert_eq!(page.status().as_u16(), 200);
    assert!(
        page.body_mut()
            .read_to_string()
            .unwrap()
            .contains("Ship it.")
    );

    let posted = http
        .post(&url("/p/demo/docs/plan"))
        .header("Cookie", &cookie)
        .header("Origin", &server.base)
        .send_form([("quote", "Ship it."), ("body", "When?")])
        .unwrap();
    assert_eq!(posted.status().as_u16(), 303);
    let comments = std::fs::read_dir(data_dir.join("projects/demo/docs/plan/comments"))
        .unwrap()
        .flatten()
        .map(|e| std::fs::read_to_string(e.path()).unwrap())
        .collect::<String>();
    assert!(comments.contains("\"author\": \"Ana\""), "{comments}");
    let log = std::process::Command::new("git")
        .args(["-C", data, "log", "-1", "--format=%an|%s"])
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&log.stdout);
    assert_eq!(
        log.trim(),
        "Ana|comment.add projects/demo/docs/plan/comments"
    );
    let written = text(&ag(&["log"]));
    assert!(
        written.contains("Ana\tcomment.add projects/demo/docs/plan/comments"),
        "{written}"
    );
    let sync = http
        .post(&url("/sync"))
        .header("Authorization", &bearer)
        .send_empty()
        .unwrap();
    assert_eq!(sync.status().as_u16(), 404);
}

#[test]
fn import_brings_a_store_to_the_server() {
    let sb = Sandbox::new();
    sb.setup("mac");
    let store = sb.a3t_home("mac");
    let doc = store.join("projects/demo/docs/plan/index.md");
    std::fs::create_dir_all(doc.parent().unwrap()).unwrap();
    std::fs::write(&doc, "---\ntitle: Plan\n---\n\nShip it.\n").unwrap();
    let local = store.join("projects/demo/local/notes.txt");
    std::fs::create_dir_all(local.parent().unwrap()).unwrap();
    std::fs::write(&local, "this machine only").unwrap();
    let data_dir = sb.root.join("server-data");
    let data = data_dir.to_str().unwrap();
    text(&sb.az("host", &sb.root, &["server", "--data", data, "init"]));
    let from = store.to_str().unwrap();
    let said = text(&sb.az(
        "host",
        &sb.root,
        &["server", "--data", data, "import", "--from", from],
    ));
    assert!(said.contains("copied from"), "{said}");
    assert!(data_dir.join("projects/demo/docs/plan/index.md").is_file());
    assert!(!data_dir.join("projects/demo/local/notes.txt").exists());
    let again = text(&sb.az(
        "host",
        &sb.root,
        &["server", "--data", data, "import", "--from", from],
    ));
    assert!(again.contains("nothing new to copy"), "{again}");
}
