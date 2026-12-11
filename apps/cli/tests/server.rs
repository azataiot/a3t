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
