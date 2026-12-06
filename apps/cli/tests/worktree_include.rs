mod common;

use common::*;
use std::path::{Path, PathBuf};

const A3T: &str = "[project]\nname = \"myapp\"\nstore = \"a3t\"\n";
const LINK: &str = ".worktreeinclude";

fn store_file(s: &Sandbox, project: &str) -> PathBuf {
    s.a3t_home("alpha")
        .join("projects")
        .join(project)
        .join("worktreeinclude")
}

fn target(repo: &Path) -> Option<PathBuf> {
    std::fs::read_link(repo.join(LINK)).ok()
}

fn doctor_line(s: &Sandbox, repo: &Path) -> Option<String> {
    stdout(&s.az("alpha", repo, &["doctor"]))
        .lines()
        .find(|l| l.starts_with("worktree include: "))
        .map(str::to_string)
}

#[test]
fn init_links_the_worktree_include_file_and_a_second_init_changes_nothing() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = s.repo("myapp", A3T);
    write(&store_file(&s, "myapp"), ".env\n");

    let out = s.az("alpha", &repo, &["init"]);
    assert_ok(&out);
    assert!(
        stdout(&out).contains("./.worktreeinclude -> a3t/worktreeinclude"),
        "{}",
        stdout(&out)
    );
    assert_eq!(target(&repo), Some(PathBuf::from("a3t/worktreeinclude")));
    assert_eq!(std::fs::read_to_string(repo.join(LINK)).unwrap(), ".env\n");
    assert_eq!(s.git(&repo, &["status", "--porcelain"]), "?? az.toml");
    let exclude = std::fs::read_to_string(repo.join(".git/info/exclude")).unwrap();

    let again = s.az("alpha", &repo, &["init"]);
    assert_ok(&again);
    assert_eq!(stdout(&again), stdout(&out));
    assert_eq!(target(&repo), Some(PathBuf::from("a3t/worktreeinclude")));
    assert_eq!(
        std::fs::read_to_string(repo.join(".git/info/exclude")).unwrap(),
        exclude
    );
    assert_eq!(s.git(&repo, &["status", "--porcelain"]), "?? az.toml");
}

#[test]
fn init_links_the_worktree_include_file_when_the_rules_link_is_refused() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = s.repo("myapp", A3T);
    write(&store_file(&s, "myapp"), ".env\n");
    write(
        &s.a3t_home("alpha").join("projects/myapp/AGENTS.md"),
        "store\n",
    );
    write(&repo.join("AGENTS.md"), "mine\n");

    let out = s.az("alpha", &repo, &["init"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("AGENTS.md"), "{}", stderr(&out));
    assert_eq!(target(&repo), Some(PathBuf::from("a3t/worktreeinclude")));
}

#[test]
fn session_start_links_the_worktree_include_file() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = s.repo("myapp", A3T);
    write(&store_file(&s, "myapp"), ".env\n");

    let out = s.az("alpha", &repo, &["hook", "session-start"]);
    assert_ok(&out);
    assert_eq!(stdout(&out), "");
    assert_eq!(target(&repo), Some(PathBuf::from("a3t/worktreeinclude")));
    assert_eq!(s.git(&repo, &["status", "--porcelain"]), "?? az.toml");

    let again = s.az("alpha", &repo, &["hook", "session-start"]);
    assert_ok(&again);
    assert_eq!(stdout(&again), "");
    assert_eq!(target(&repo), Some(PathBuf::from("a3t/worktreeinclude")));
}

#[test]
fn no_store_file_gives_no_link_and_no_line() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = s.repo("myapp", A3T);

    let init = s.az("alpha", &repo, &["init"]);
    assert_ok(&init);
    assert!(
        !stdout(&init).contains("worktreeinclude"),
        "{}",
        stdout(&init)
    );
    let hook = s.az("alpha", &repo, &["hook", "session-start"]);
    assert_ok(&hook);
    assert_eq!(stdout(&hook), "");
    assert!(std::fs::symlink_metadata(repo.join(LINK)).is_err());
    assert_eq!(doctor_line(&s, &repo), None);

    write(&repo.join(LINK), "mine\n");
    let hook = s.az("alpha", &repo, &["hook", "session-start"]);
    assert_ok(&hook);
    assert_eq!(stdout(&hook), "");
    assert_eq!(doctor_line(&s, &repo), None);
}

#[test]
fn a_file_of_the_repo_is_kept_and_a_line_names_it() {
    let s = Sandbox::new();
    s.setup("alpha");

    let real = s.repo("real", "[project]\nname = \"real\"\nstore = \"a3t\"\n");
    write(&store_file(&s, "real"), "store\n");
    write(&real.join(LINK), "mine\n");
    let out = s.az("alpha", &real, &["hook", "session-start"]);
    assert_ok(&out);
    assert!(stdout(&out).contains(LINK), "{}", stdout(&out));
    assert!(stdout(&out).contains("real file"), "{}", stdout(&out));
    let init = s.az("alpha", &real, &["init"]);
    assert!(!init.status.success());
    assert!(stderr(&init).contains(LINK), "{}", stderr(&init));
    assert_eq!(std::fs::read_to_string(real.join(LINK)).unwrap(), "mine\n");
    assert_eq!(target(&real), None);

    let other = s.repo("other", "[project]\nname = \"other\"\nstore = \"a3t\"\n");
    write(&store_file(&s, "other"), "store\n");
    write(&other.join("mine.txt"), "mine\n");
    std::os::unix::fs::symlink("mine.txt", other.join(LINK)).unwrap();
    let out = s.az("alpha", &other, &["hook", "session-start"]);
    assert_ok(&out);
    assert!(
        stdout(&out).contains("links to mine.txt"),
        "{}",
        stdout(&out)
    );
    assert_eq!(target(&other), Some(PathBuf::from("mine.txt")));

    let tracked = s.repo(
        "tracked",
        "[project]\nname = \"tracked\"\nstore = \"a3t\"\n",
    );
    write(&store_file(&s, "tracked"), "store\n");
    write(&tracked.join(LINK), "mine\n");
    s.git(&tracked, &["add", LINK]);
    s.git(&tracked, &["commit", "-q", "-m", "include"]);
    std::fs::remove_file(tracked.join(LINK)).unwrap();
    let out = s.az("alpha", &tracked, &["hook", "session-start"]);
    assert_ok(&out);
    assert!(stdout(&out).contains("tracks"), "{}", stdout(&out));
    assert!(std::fs::symlink_metadata(tracked.join(LINK)).is_err());
}

#[test]
fn doctor_names_the_state_of_the_worktree_include_link() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = s.repo("myapp", A3T);
    write(&store_file(&s, "myapp"), ".env\n");

    assert_eq!(
        doctor_line(&s, &repo).as_deref(),
        Some(
            "worktree include: the store holds worktreeinclude, but ./.worktreeinclude is missing. Run `az init`"
        )
    );

    assert_ok(&s.az("alpha", &repo, &["init"]));
    let out = stdout(&s.az("alpha", &repo, &["doctor"]));
    assert!(
        out.lines()
            .any(|l| l == "worktree include: ./.worktreeinclude links to the store"),
        "{out}"
    );
    assert!(!out.contains("root link: "), "{out}");

    std::fs::remove_file(repo.join(LINK)).unwrap();
    write(&repo.join(LINK), "mine\n");
    assert_eq!(
        doctor_line(&s, &repo).as_deref(),
        Some(
            "worktree include: ./.worktreeinclude is blocked by another file, so the store file is not linked"
        )
    );

    std::fs::remove_file(repo.join(LINK)).unwrap();
    std::os::unix::fs::symlink("az.toml", repo.join(LINK)).unwrap();
    assert!(
        doctor_line(&s, &repo).unwrap().contains("blocked"),
        "a link to another file"
    );

    std::fs::remove_file(repo.join(LINK)).unwrap();
    write(&repo.join(LINK), "mine\n");
    s.git(&repo, &["add", "-f", LINK]);
    std::fs::remove_file(repo.join(LINK)).unwrap();
    assert!(
        doctor_line(&s, &repo).unwrap().contains("blocked"),
        "a file that git tracks"
    );
}

#[test]
fn sync_carries_the_worktree_include_file_to_the_remote() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = s.repo("myapp", A3T);
    assert_ok(&s.az("alpha", &repo, &["init"]));
    let home = s.a3t_home("alpha");
    write(&store_file(&s, "myapp"), ".env\n");

    assert_ok(&s.az("alpha", &repo, &["sync"]));

    git(&home, &["fetch", "-q", "origin"]);
    let files = git(&home, &["ls-tree", "-r", "--name-only", "FETCH_HEAD"]);
    assert!(
        files.lines().any(|l| l == "projects/myapp/worktreeinclude"),
        "{files}"
    );
    assert_eq!(
        git(
            &home,
            &["show", "FETCH_HEAD:projects/myapp/worktreeinclude"]
        ),
        ".env"
    );
}
