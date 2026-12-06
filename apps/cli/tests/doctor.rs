mod common;

use common::*;

#[test]
fn doctor_names_each_root_link_that_points_outside_the_repo_and_the_store() {
    let s = Sandbox::new();
    s.setup("east");
    let repo = s.repo("work", "[project]\nname = \"alpha\"\n");
    write(
        &s.a3t_home("east").join("projects/alpha/AGENTS.md"),
        "# Rules\n",
    );
    assert_ok(&s.az("east", &repo, &["init"]));
    assert!(std::fs::read_link(repo.join("AGENTS.md")).is_ok());
    let elsewhere = s.root.join("elsewhere/alpha");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::create_dir_all(repo.join("sub")).unwrap();
    let link = |target: &std::path::Path, at: &str| {
        std::os::unix::fs::symlink(target, repo.join(at)).unwrap();
    };
    link(&elsewhere, "notes");
    link(&s.root.join("gone/alpha"), "stale");
    link(std::path::Path::new("../elsewhere/alpha"), "relative");
    link(std::path::Path::new("sub"), "inner");
    link(
        &s.a3t_home("east").join("projects/alpha/docs"),
        "store-docs",
    );
    std::os::unix::fs::symlink(&elsewhere, repo.join("sub/deep")).unwrap();

    let out = stdout(&s.az("east", &repo, &["doctor"]));

    let lines: Vec<&str> = out
        .lines()
        .filter(|l| l.starts_with("root link: "))
        .collect();
    let mut named: Vec<&str> = lines
        .iter()
        .map(|l| {
            l.strip_prefix("root link: ./")
                .unwrap()
                .split_once(' ')
                .unwrap()
                .0
        })
        .collect();
    named.sort();
    assert_eq!(named, ["notes", "relative", "stale"], "{out}");
    assert!(
        lines.contains(
            &format!(
                "root link: ./notes points outside the repo and the store, to {}",
                elsewhere.display()
            )
            .as_str()
        ),
        "{out}"
    );
}
