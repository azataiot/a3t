mod common;

use common::*;
use std::path::PathBuf;

fn project(s: &Sandbox) -> (PathBuf, PathBuf) {
    s.setup("east");
    let repo = s.repo("work", "[project]\nname = \"alpha\"\n");
    assert_ok(&s.az("east", &repo, &["init"]));
    (repo, s.a3t_home("east").join("projects/alpha"))
}

fn remote_files(s: &Sandbox) -> Vec<String> {
    git(
        &s.root.join("store.git"),
        &["ls-tree", "-r", "--name-only", "main"],
    )
    .lines()
    .map(str::to_string)
    .collect()
}

#[test]
fn init_makes_a_local_folder_that_the_store_ignores() {
    let s = Sandbox::new();
    let (_, project) = project(&s);
    assert!(project.join("local").is_dir());
    let store = s.a3t_home("east");
    let ignore = std::fs::read_to_string(store.join(".gitignore")).unwrap();
    assert!(
        ignore.lines().any(|l| l == "/projects/*/local/"),
        "{ignore}"
    );
    write(&project.join("local/note.txt"), "this machine\n");
    let status = git_env(
        &s.root,
        &store,
        &["status", "--porcelain", "--untracked-files=all"],
    );
    assert!(!status.contains("local/"), "{status}");
}

#[test]
fn sync_never_sends_the_local_folder_even_when_the_ignore_lets_it_in() {
    let s = Sandbox::new();
    let (repo, project) = project(&s);
    let ignore = s.a3t_home("east").join(".gitignore");
    let text = std::fs::read_to_string(&ignore).unwrap();
    std::fs::write(
        &ignore,
        format!("{text}!/projects/*/local/\n!/projects/*/local/**\n"),
    )
    .unwrap();
    write(&project.join("local/note.txt"), "this machine\n");
    write(&project.join("local/sub/deep.txt"), "this machine\n");
    write(&project.join("docs/plan.md"), "# Plan\n");
    write(&project.join("docs/local/index.md"), "# Local\n");

    assert_ok(&s.az("east", &repo, &["sync"]));

    let files = remote_files(&s);
    assert!(
        files.contains(&"projects/alpha/docs/plan.md".to_string()),
        "{files:?}"
    );
    assert!(
        files.contains(&"projects/alpha/docs/local/index.md".to_string()),
        "{files:?}"
    );
    assert!(
        !files.iter().any(|f| f.starts_with("projects/alpha/local/")),
        "{files:?}"
    );
}

#[test]
fn sync_refuses_a_tracked_file_in_the_local_folder() {
    let s = Sandbox::new();
    let (repo, project) = project(&s);
    let store = s.a3t_home("east");
    write(&project.join("local/note.txt"), "this machine\n");
    git_env(
        &s.root,
        &store,
        &["add", "-f", "--", "projects/alpha/local/note.txt"],
    );

    let out = s.az("east", &repo, &["sync"]);

    assert!(!out.status.success(), "{}", stdout(&out));
    assert!(
        stderr(&out).contains("projects/alpha/local/note.txt"),
        "{}",
        stderr(&out)
    );
    let pushed = git_command()
        .arg("-C")
        .arg(s.root.join("store.git"))
        .args(["ls-tree", "-r", "--name-only", "main"])
        .output()
        .unwrap();
    assert!(
        !String::from_utf8_lossy(&pushed.stdout).contains("local/note.txt"),
        "the local file reached the remote"
    );
}

#[test]
fn a_committed_local_file_stays_off_the_remote_once_untracked() {
    let s = Sandbox::new();
    let (repo, project) = project(&s);
    let store = s.a3t_home("east");
    write(&project.join("local/note.txt"), "first\n");
    git_env(
        &s.root,
        &store,
        &["add", "-f", "--", "projects/alpha/local/note.txt"],
    );
    git_env(&s.root, &store, &["commit", "-q", "-m", "by hand"]);
    let refused = s.az("east", &repo, &["sync"]);
    assert!(!refused.status.success(), "{}", stdout(&refused));
    assert!(
        stderr(&refused).contains("projects/alpha/local/note.txt"),
        "{}",
        stderr(&refused)
    );

    git_env(
        &s.root,
        &store,
        &[
            "rm",
            "-q",
            "--cached",
            "--",
            "projects/alpha/local/note.txt",
        ],
    );
    write(&project.join("local/note.txt"), "second\n");
    write(&project.join("docs/plan.md"), "# Plan\n");
    assert_ok(&s.az("east", &repo, &["sync"]));
    let sent = git(
        &s.root.join("store.git"),
        &["show", "main:projects/alpha/local/note.txt"],
    );
    assert_eq!(sent, "first", "sync committed the local file");

    git_env(&s.root, &store, &["commit", "-q", "-m", "untrack"]);
    assert_ok(&s.az("east", &repo, &["sync"]));

    let files = remote_files(&s);
    assert!(
        files.contains(&"projects/alpha/docs/plan.md".to_string()),
        "{files:?}"
    );
    assert!(
        !files.iter().any(|f| f.starts_with("projects/alpha/local/")),
        "{files:?}"
    );
    assert_eq!(
        std::fs::read_to_string(project.join("local/note.txt")).unwrap(),
        "second\n"
    );
}

#[test]
fn sync_restores_a_missing_ignore_file_and_keeps_the_local_folder() {
    let s = Sandbox::new();
    let (repo, project) = project(&s);
    std::fs::remove_file(s.a3t_home("east").join(".gitignore")).unwrap();
    write(&project.join("local/note.txt"), "this machine\n");
    write(&project.join("docs/plan.md"), "# Plan\n");

    assert_ok(&s.az("east", &repo, &["sync"]));

    let files = remote_files(&s);
    assert!(
        files.contains(&"projects/alpha/docs/plan.md".to_string()),
        "{files:?}"
    );
    assert!(
        !files.iter().any(|f| f.starts_with("projects/alpha/local/")),
        "{files:?}"
    );
}

#[test]
fn doctor_prints_the_size_of_the_local_folder() {
    let s = Sandbox::new();
    let (repo, project) = project(&s);
    write(&project.join("local/a.txt"), "12345\n");
    write(&project.join("local/sub/b.txt"), "1234\n");
    let out = stdout(&s.az("east", &repo, &["doctor"]));
    assert!(
        out.lines()
            .any(|l| l == "local: ./a3t/local holds 2 file(s), 11 bytes, on this machine only"),
        "{out}"
    );
}
