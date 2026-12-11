mod common;

use common::*;
use std::path::{Path, PathBuf};

const TOML: &str = "[project]\nname = \"demo\"\n";
const CURRENT: &str = env!("CARGO_PKG_VERSION");

fn ag(s: &Sandbox, cwd: &Path, args: &[&str]) -> std::process::Output {
    s.az("east", cwd, args)
}

// The built binary under another name, as an install from before the rename
// has it.
fn installed_as(s: &Sandbox, name: &str) -> PathBuf {
    let bin = s.root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let path = bin.join(name);
    std::fs::copy(env!("CARGO_BIN_EXE_ag"), &path).unwrap();
    path
}

#[test]
fn ag_toml_comes_before_az_toml_and_az_toml_still_works_alone() {
    let s = Sandbox::new();
    let repo = s.repo("work", TOML).canonicalize().unwrap();
    let out = ag(&s, &repo, &["config", "check"]);
    assert_ok(&out);
    assert_eq!(stdout(&out), repo.join("az.toml").display().to_string());

    std::fs::write(repo.join("ag.toml"), "[project]\nname = \"other\"\n").unwrap();
    let out = ag(&s, &repo, &["config", "check"]);
    assert_ok(&out);
    assert_eq!(stdout(&out), repo.join("ag.toml").display().to_string());
}

#[test]
fn migrate_shows_the_rename_first_and_makes_it_with_yes() {
    let s = Sandbox::new();
    let repo = s.repo("work", TOML).canonicalize().unwrap();
    s.git(&repo, &["add", "az.toml"]);
    s.git(&repo, &["commit", "-qm", "project file"]);

    let plan = ag(&s, &repo, &["migrate"]);
    assert_ok(&plan);
    let text = stdout(&plan);
    assert!(text.starts_with("ag migrate would:\n"), "{text}");
    assert!(
        text.contains(&format!(
            "rename {} to {} with git mv",
            repo.join("az.toml").display(),
            repo.join("ag.toml").display()
        )),
        "{text}"
    );
    assert!(text.contains("run it again with --yes"), "{text}");
    assert!(repo.join("az.toml").is_file());
    assert!(!repo.join("ag.toml").exists());

    let done = ag(&s, &repo, &["migrate", "--yes"]);
    assert_ok(&done);
    assert!(
        stdout(&done).starts_with("done: rename"),
        "{}",
        stdout(&done)
    );
    assert_eq!(std::fs::read_to_string(repo.join("ag.toml")).unwrap(), TOML);
    assert!(!repo.join("az.toml").exists());
    let status = s.git(&repo, &["status", "--porcelain"]);
    assert!(status.contains("R  az.toml -> ag.toml"), "{status}");

    let again = ag(&s, &repo, &["migrate"]);
    assert_ok(&again);
    assert!(
        stdout(&again).starts_with("nothing to move"),
        "{}",
        stdout(&again)
    );
}

#[test]
fn migrate_keep_copies_and_leaves_az_toml() {
    let s = Sandbox::new();
    let repo = s.repo("work", TOML).canonicalize().unwrap();
    let out = ag(&s, &repo, &["migrate", "--yes", "--keep"]);
    assert_ok(&out);
    assert_eq!(std::fs::read_to_string(repo.join("ag.toml")).unwrap(), TOML);
    assert_eq!(std::fs::read_to_string(repo.join("az.toml")).unwrap(), TOML);
    let note = ag(&s, &repo, &["migrate"]);
    assert!(
        stdout(&note).contains("is ignored because"),
        "{}",
        stdout(&note)
    );
}

#[test]
fn az_migrate_adds_an_ag_link_beside_az() {
    let s = Sandbox::new();
    let az = installed_as(&s, "az");
    let repo = s.repo("work", TOML).canonicalize().unwrap();
    std::fs::rename(repo.join("az.toml"), repo.join("ag.toml")).unwrap();
    let ag_link = az.with_file_name("ag");

    let plan = s.run_as(az.to_str().unwrap(), "east", &repo, &["migrate"]);
    assert_ok(&plan);
    assert!(
        stdout(&plan).contains(&format!("link {} to az", ag_link.display())),
        "{}",
        stdout(&plan)
    );
    assert!(std::fs::symlink_metadata(&ag_link).is_err());

    let done = s.run_as(az.to_str().unwrap(), "east", &repo, &["migrate", "--yes"]);
    assert_ok(&done);
    assert_eq!(std::fs::read_link(&ag_link).unwrap(), PathBuf::from("az"));
    let version = s.run_as(ag_link.to_str().unwrap(), "east", &repo, &["--version"]);
    assert_eq!(stdout(&version), format!("ag {CURRENT}"));
}

#[test]
fn the_former_name_keeps_its_output_and_says_nothing_off_a_terminal() {
    let s = Sandbox::new();
    let az = installed_as(&s, "az");
    let out = s.run_as(az.to_str().unwrap(), "east", &s.root, &["--version"]);
    assert_ok(&out);
    assert_eq!(stdout(&out), format!("az {CURRENT}"));
    assert_eq!(stderr(&out), "");
}
