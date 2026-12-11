mod common;

use common::*;
use std::path::{Path, PathBuf};

fn agent_home(s: &Sandbox) -> PathBuf {
    s.root.join("home")
}

fn slug(path: &Path) -> String {
    path.display().to_string().replace(['/', '.'], "-")
}

fn myapp(s: &Sandbox, machine: &str, dir: &str) -> PathBuf {
    let repo = s.repo(dir, "[project]\nname = \"myapp\"\n");
    assert_ok(&s.az(machine, &repo, &["init"]));
    repo.canonicalize().unwrap()
}

fn files(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if e.file_type().unwrap().is_dir() {
                walk(base, &p, out);
            } else {
                out.push(p.strip_prefix(base).unwrap().display().to_string());
            }
        }
    }
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn claude_memory_from_two_checkouts_shares_one_store_folder() {
    let s = Sandbox::new();
    s.setup("alpha");
    let one = myapp(&s, "alpha", "work");
    let two = myapp(&s, "alpha", "work.wt");
    assert_ok(&s.az("alpha", &one, &["memory", "link", "claude"]));
    assert_ok(&s.az("alpha", &two, &["memory", "link", "claude"]));
    let target = s.a3t_home("alpha").join("projects/myapp/memory/claude");
    let link_one = agent_home(&s).join(format!(".claude/projects/{}/memory", slug(&one)));
    let link_two = agent_home(&s).join(format!(".claude/projects/{}/memory", slug(&two)));
    assert!(slug(&two).contains("-work-wt"), "{}", slug(&two));
    assert_eq!(std::fs::read_link(&link_one).unwrap(), target);
    assert_eq!(std::fs::read_link(&link_two).unwrap(), target);
    std::fs::write(link_one.join("note.md"), "shared\n").unwrap();
    assert_eq!(
        std::fs::read_to_string(link_two.join("note.md")).unwrap(),
        "shared\n"
    );
    let again = s.az("alpha", &one, &["memory", "link", "claude"]);
    assert_ok(&again);
    assert!(
        stdout(&again).contains("already linked"),
        "{}",
        stdout(&again)
    );
}

#[test]
fn adoption_copies_every_file_keeps_a_backup_and_stops_on_a_clash() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = myapp(&s, "alpha", "work");
    let grok = agent_home(&s).join(".grok/memory-v2");
    write(&grok.join("global/MEMORY.md"), "# notes\n");
    write(
        &grok.join("workspaces/myapp-1a2b3c4d/topics/one.md"),
        "topic\n",
    );
    write(&grok.join("global/memory_state.sqlite"), "db");
    write(&grok.join("global/memory_state.sqlite-wal"), "wal");
    assert_ok(&s.az("alpha", &repo, &["memory", "link", "grok"]));
    let target = s.a3t_home("alpha").join("memory/grok/alpha");
    assert_eq!(std::fs::read_link(&grok).unwrap(), target);
    assert_eq!(
        files(&target),
        vec![
            "global/MEMORY.md",
            "global/memory_state.sqlite",
            "global/memory_state.sqlite-wal",
            "workspaces/myapp-1a2b3c4d/topics/one.md"
        ]
    );
    assert_eq!(
        std::fs::read(target.join("global/memory_state.sqlite")).unwrap(),
        b"db"
    );
    assert_eq!(
        std::fs::read(target.join("global/memory_state.sqlite-wal")).unwrap(),
        b"wal"
    );
    let backups: Vec<_> = std::fs::read_dir(agent_home(&s).join(".grok"))
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("memory-v2.a3t-backup-")
        })
        .collect();
    assert_eq!(backups.len(), 1);
    assert_ok(&s.az("alpha", &s.root, &["sync"]));
    let tracked = git(&s.a3t_home("alpha"), &["ls-files", "memory"]);
    assert_eq!(
        tracked,
        "memory/grok/alpha/global/MEMORY.md\nmemory/grok/alpha/workspaces/myapp-1a2b3c4d/topics/one.md"
    );

    let claude = agent_home(&s).join(format!(".claude/projects/{}/memory", slug(&repo)));
    write(&claude.join("note.md"), "local\n");
    write(
        &s.a3t_home("alpha")
            .join("projects/myapp/memory/claude/note.md"),
        "stored\n",
    );
    let out = s.az("alpha", &repo, &["memory", "link", "claude"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("note.md"), "{}", stderr(&out));
    assert!(
        !std::fs::symlink_metadata(&claude)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        std::fs::read_to_string(claude.join("note.md")).unwrap(),
        "local\n"
    );
}

#[test]
fn a_folder_linked_elsewhere_is_left_alone_unless_adopted() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = myapp(&s, "alpha", "work");
    let elsewhere = s.root.join("old-store/memory");
    write(&elsewhere.join("old.md"), "old\n");
    let link = agent_home(&s).join(format!(".claude/projects/{}/memory", slug(&repo)));
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
    let out = s.az("alpha", &repo, &["memory", "link", "claude"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("--adopt-link"), "{}", stderr(&out));
    assert_eq!(std::fs::read_link(&link).unwrap(), elsewhere);
    assert_ok(&s.az(
        "alpha",
        &repo,
        &["memory", "link", "claude", "--adopt-link"],
    ));
    let target = s.a3t_home("alpha").join("projects/myapp/memory/claude");
    assert_eq!(std::fs::read_link(&link).unwrap(), target);
    assert_eq!(
        std::fs::read_to_string(target.join("old.md")).unwrap(),
        "old\n"
    );
    assert!(elsewhere.join("old.md").exists());
}

#[test]
fn codex_memory_is_copied_one_way_and_keeps_its_own_repository() {
    let s = Sandbox::new();
    s.setup("alpha");
    s.setup("beta");
    let repo = myapp(&s, "alpha", "work");
    let codex = agent_home(&s).join(".codex/memories");
    write(&codex.join("MEMORY.md"), "# alpha notes\n");
    git_env(&s.root, &codex, &["init", "-q"]);
    git_env(&s.root, &codex, &["add", "MEMORY.md"]);
    git_env(&s.root, &codex, &["commit", "-qm", "baseline"]);
    write(&codex.join(".codex-baseline/codex-baseline.lock"), "");
    write(&codex.join("state.sqlite"), "db");
    write(&codex.join("state.sqlite-shm"), "shm");
    write(&codex.join("consolidate_tmp.py"), "print(1)\n");
    write(&codex.join("skills/x/SKILL.md"), "# skill\n");
    write(&codex.join("extensions/e.md"), "ext\n");
    assert_ok(&s.az("alpha", &repo, &["memory", "link", "codex"]));
    assert_ok(&s.az("alpha", &s.root, &["sync"]));
    assert_ok(&s.az("beta", &s.root, &["sync"]));
    let tracked = git(&s.a3t_home("beta"), &["ls-files", "memory"]);
    assert_eq!(tracked, "memory/codex/alpha/MEMORY.md");
    assert!(codex.join(".git").is_dir());
    assert!(
        !std::fs::symlink_metadata(&codex)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    write(&codex.join("MEMORY.md"), "# alpha notes, newer\n");
    assert_ok(&s.az("alpha", &s.root, &["sync"]));
    let copy = s.a3t_home("alpha").join("memory/codex/alpha/MEMORY.md");
    assert_eq!(
        std::fs::read_to_string(&copy).unwrap(),
        "# alpha notes, newer\n"
    );
    std::fs::remove_file(codex.join("MEMORY.md")).unwrap();
    let no_machine = s.az("alpha", &repo, &["memory", "restore", "codex"]);
    assert!(!no_machine.status.success());
    assert_ok(&s.az(
        "alpha",
        &repo,
        &["memory", "restore", "codex", "--machine", "alpha"],
    ));
    assert_eq!(
        std::fs::read_to_string(codex.join("MEMORY.md")).unwrap(),
        "# alpha notes, newer\n"
    );
    let again = s.az(
        "alpha",
        &repo,
        &["memory", "restore", "codex", "--machine", "alpha"],
    );
    assert!(
        !again.status.success(),
        "restore over existing notes must refuse"
    );
}

#[test]
fn a_bad_codex_round_skips_the_copy_but_not_the_sync() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = myapp(&s, "alpha", "work");
    let codex = agent_home(&s).join(".codex/memories");
    write(&codex.join("MEMORY.md"), "# notes\n");
    write(&codex.join("rollout_summaries/a.md"), "a\n");
    assert_ok(&s.az("alpha", &repo, &["memory", "link", "codex"]));
    let copy = s.a3t_home("alpha").join("memory/codex/alpha");
    write(
        &codex.join("raw_memories.md"),
        "ok\ntoken = abcdefgh12345678\n",
    );
    write(
        &s.a3t_home("alpha").join("projects/myapp/docs/note.md"),
        "doc\n",
    );
    let out = s.az("alpha", &s.root, &["sync"]);
    assert_ok(&out);
    let text = stdout(&out);
    assert!(
        text.contains("codex memory: skipped") && text.contains("raw_memories.md:2"),
        "{text}"
    );
    assert!(!text.contains("abcdefgh"), "{text}");
    assert!(!copy.join("raw_memories.md").exists());
    assert!(git(&s.a3t_home("alpha"), &["ls-files"]).contains("projects/myapp/docs/note.md"));
    std::fs::remove_file(codex.join("raw_memories.md")).unwrap();
    std::fs::remove_file(codex.join("MEMORY.md")).unwrap();
    let out = s.az("alpha", &s.root, &["sync"]);
    assert_ok(&out);
    assert!(
        stdout(&out).contains("codex memory: skipped"),
        "{}",
        stdout(&out)
    );
    assert!(
        copy.join("MEMORY.md").is_file(),
        "an emptied source must not wipe the copy"
    );
}

#[test]
fn adoption_is_refused_while_a_file_is_open() {
    if which("lsof").is_err() {
        return;
    }
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = myapp(&s, "alpha", "work");
    let grok = agent_home(&s).join(".grok/memory-v2");
    write(&grok.join("global/state.sqlite-wal"), "wal");
    let mut holder = std::process::Command::new("sleep")
        .arg("30")
        .stdin(std::fs::File::open(grok.join("global/state.sqlite-wal")).unwrap())
        .spawn()
        .unwrap();
    let out = s.az("alpha", &repo, &["memory", "link", "grok"]);
    let _ = holder.kill();
    let _ = holder.wait();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("open"), "{}", stderr(&out));
    assert!(
        !std::fs::symlink_metadata(&grok)
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[test]
fn the_secret_screen_names_line_numbers_and_copies_nothing() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = myapp(&s, "alpha", "work");
    let codex = agent_home(&s).join(".codex/memories");
    write(
        &codex.join("raw_memories.md"),
        "line one\nline two\nran psql postgres://app:hunter2secret@db/x\n",
    );
    write(&codex.join("MEMORY.md"), "# fine\n");
    let out = s.az("alpha", &repo, &["memory", "link", "codex"]);
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(err.contains("raw_memories.md:3"), "{err}");
    assert!(!err.contains("hunter2"), "{err}");
    assert!(!s.a3t_home("alpha").join("memory/codex").exists());
    assert!(
        !std::fs::symlink_metadata(&codex)
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[test]
fn memory_show_reads_another_agents_notes_and_filters_grok_by_project() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = myapp(&s, "alpha", "work");
    let grok = agent_home(&s).join(".grok/memory-v2");
    write(&grok.join("global/MEMORY.md"), "global note\n");
    write(&grok.join("workspaces/myapp-1a2b3c4d/MEMORY.md"), "mine\n");
    write(
        &grok.join("workspaces/other-9f8e7d6c/MEMORY.md"),
        "theirs\n",
    );
    assert_ok(&s.az("alpha", &repo, &["memory", "link", "grok"]));
    let all = stdout(&s.az("alpha", &repo, &["memory", "show", "grok"]));
    assert!(all.contains("global note") && all.contains("mine") && all.contains("theirs"));
    let mine = stdout(&s.az(
        "alpha",
        &repo,
        &["memory", "show", "grok", "--project", "myapp"],
    ));
    assert!(
        mine.contains("mine") && !mine.contains("theirs") && !mine.contains("global note"),
        "{mine}"
    );
    let list = stdout(&s.az("alpha", &repo, &["memory", "list"]));
    assert!(
        list.contains("grok/alpha") && list.contains("linked here"),
        "{list}"
    );
}

#[test]
fn skills_link_adds_ignored_links_and_removes_only_its_own() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = myapp(&s, "alpha", "work");
    let skills = s.a3t_home("alpha").join("projects/myapp/skills");
    write(
        &skills.join("deploy-check/SKILL.md"),
        "---\nname: deploy-check\n---\n",
    );
    write(
        &skills.join("seed-data/SKILL.md"),
        "---\nname: seed-data\n---\n",
    );
    write(&repo.join(".claude/skills/own-skill/SKILL.md"), "mine\n");
    git_env(
        &s.root,
        &repo,
        &["add", ".claude/skills/own-skill/SKILL.md", "az.toml"],
    );
    git_env(&s.root, &repo, &["commit", "-qm", "base"]);
    assert_ok(&s.az("alpha", &repo, &["skills", "link"]));
    for base in [".claude/skills", ".agents/skills"] {
        for skill in ["deploy-check", "seed-data"] {
            assert_eq!(
                std::fs::read_link(repo.join(base).join(skill)).unwrap(),
                skills.join(skill)
            );
        }
    }
    assert_eq!(git_env(&s.root, &repo, &["status", "--porcelain"]), "");
    let again = s.az("alpha", &repo, &["skills", "link"]);
    assert_ok(&again);
    assert!(
        stdout(&again).contains("nothing to change"),
        "{}",
        stdout(&again)
    );
    std::fs::remove_dir_all(skills.join("seed-data")).unwrap();
    assert_ok(&s.az("alpha", &repo, &["skills", "link"]));
    assert!(std::fs::symlink_metadata(repo.join(".claude/skills/seed-data")).is_err());
    assert!(std::fs::symlink_metadata(repo.join(".agents/skills/seed-data")).is_err());
    assert!(repo.join(".claude/skills/own-skill/SKILL.md").is_file());
    assert_eq!(git_env(&s.root, &repo, &["status", "--porcelain"]), "");
    let list = stdout(&s.az("alpha", &repo, &["skills", "list"]));
    assert!(
        list.contains("deploy-check") && !list.contains("seed-data"),
        "{list}"
    );
}

#[test]
fn doctor_names_an_agent_folder_that_is_not_linked() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = myapp(&s, "alpha", "work");
    write(&agent_home(&s).join(".codex/memories/MEMORY.md"), "x\n");
    let out = stdout(&s.az("alpha", &repo, &["doctor"]));
    assert!(out.contains("codex memory: not linked"), "{out}");
    assert_ok(&s.az("alpha", &repo, &["memory", "link", "codex"]));
    let out = stdout(&s.az("alpha", &repo, &["doctor"]));
    assert!(out.contains("codex memory: linked"), "{out}");
}

#[test]
fn review_round_one_holes_are_closed() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = myapp(&s, "alpha", "work");
    let home = s.a3t_home("alpha");

    let grok = agent_home(&s).join(".grok/memory-v2");
    write(&grok.join("global/MEMORY.md"), "# notes\n");
    write(&grok.join(".gitignore"), "!state.sqlite\n");
    write(&grok.join("state.sqlite"), "db");
    let out = s.az("alpha", &repo, &["memory", "link", "grok"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains(".gitignore"), "{}", stderr(&out));
    assert!(!home.join("memory/grok").exists());
    std::fs::remove_file(grok.join(".gitignore")).unwrap();

    let mut bytes = b"line\n{\"password\":\"example-secret-value\"}\n".to_vec();
    bytes.extend_from_slice(&[0xff, b'\n']);
    std::fs::write(grok.join("global/raw.md"), &bytes).unwrap();
    let out = s.az("alpha", &repo, &["memory", "link", "grok"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("global/raw.md:2"), "{}", stderr(&out));
    std::fs::remove_file(grok.join("global/raw.md")).unwrap();

    assert_ok(&s.az("alpha", &repo, &["memory", "link", "grok"]));
    assert_eq!(
        std::fs::read(grok.join("global/MEMORY.md")).unwrap(),
        b"# notes\n"
    );
    let backup = std::fs::read_dir(agent_home(&s).join(".grok"))
        .unwrap()
        .flatten()
        .find(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("memory-v2.a3t-backup-")
        })
        .unwrap()
        .path();
    assert_eq!(
        std::fs::read(backup.join("global/MEMORY.md")).unwrap(),
        b"# notes\n"
    );
    write(
        &grok.join("global/later.md"),
        "api_key: example-secret-value\n",
    );
    let out = s.az("alpha", &s.root, &["sync"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("later.md:1"), "{}", stderr(&out));
    assert!(!stderr(&out).contains("example-secret"), "{}", stderr(&out));
    assert!(!git(&home, &["ls-files"]).contains("later.md"));
    std::fs::remove_file(grok.join("global/later.md")).unwrap();
    assert_ok(&s.az("alpha", &s.root, &["sync"]));

    let codex = agent_home(&s).join(".codex/memories");
    write(&codex.join("MEMORY.md"), "m\n");
    write(&codex.join("a.md"), "a\n");
    write(&codex.join("b.md"), "b\n");
    assert_ok(&s.az("alpha", &repo, &["memory", "link", "codex"]));
    std::fs::remove_file(codex.join("a.md")).unwrap();
    std::fs::remove_file(codex.join("b.md")).unwrap();
    let out = s.az("alpha", &s.root, &["sync"]);
    assert!(
        stdout(&out).contains("codex memory: skipped"),
        "{}",
        stdout(&out)
    );
    assert!(home.join("memory/codex/alpha/a.md").is_file());

    std::fs::remove_dir_all(&codex).unwrap();
    std::os::unix::fs::symlink(s.root.join("shared"), &codex).unwrap();
    std::fs::create_dir_all(s.root.join("shared")).unwrap();
    let out = s.az(
        "alpha",
        &repo,
        &["memory", "restore", "codex", "--machine", "alpha"],
    );
    assert!(!out.status.success());
    assert_eq!(std::fs::read_dir(s.root.join("shared")).unwrap().count(), 0);
}

#[test]
fn adopt_link_reads_a_relative_link_from_its_own_folder() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = myapp(&s, "alpha", "work");
    let link = agent_home(&s).join(format!(".claude/projects/{}/memory", slug(&repo)));
    let old = link.with_file_name("old-memory");
    write(&old.join("kept.md"), "kept\n");
    std::os::unix::fs::symlink("old-memory", &link).unwrap();
    assert_ok(&s.az(
        "alpha",
        &repo,
        &["memory", "link", "claude", "--adopt-link"],
    ));
    let target = s.a3t_home("alpha").join("projects/myapp/memory/claude");
    assert_eq!(
        std::fs::read_to_string(target.join("kept.md")).unwrap(),
        "kept\n"
    );
}

#[test]
fn skills_link_stays_inside_the_checkout_and_respects_real_folders() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = myapp(&s, "alpha", "work");
    let skills = s.a3t_home("alpha").join("projects/myapp/skills");
    write(&skills.join("deploy/SKILL.md"), "---\nname: deploy\n---\n");
    write(&repo.join(".claude/skills/deploy/SKILL.md"), "mine\n");
    let outside = s.root.join("global-skills");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::create_dir_all(repo.join(".agents")).unwrap();
    std::os::unix::fs::symlink(&outside, repo.join(".agents/skills")).unwrap();
    let out = s.az("alpha", &repo, &["skills", "link"]);
    assert_eq!(
        std::fs::read_to_string(repo.join(".claude/skills/deploy/SKILL.md")).unwrap(),
        "mine\n"
    );
    assert!(
        !outside.join("deploy").exists(),
        "a link landed outside the checkout"
    );
    assert!(stdout(&out).contains(".agents/skills") || stderr(&out).contains(".agents/skills"));

    let top = s.repo("mono", "[project]\nname = \"other\"\n");
    let nested = top.join("apps/web");
    write(&nested.join("az.toml"), "[project]\nname = \"myapp\"\n");
    assert_ok(&s.az("alpha", &nested, &["skills", "link"]));
    let status = git_env(
        &s.root,
        &top,
        &["status", "--porcelain", "--untracked-files=all"],
    );
    assert!(!status.contains("skills/deploy"), "{status}");
}

#[test]
fn review_round_two_holes_are_closed() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = myapp(&s, "alpha", "work");
    let home = s.a3t_home("alpha");
    let grok = agent_home(&s).join(".grok/memory-v2");
    write(&grok.join("global/MEMORY.md"), "# notes\n");
    assert_ok(&s.az("alpha", &repo, &["memory", "link", "grok"]));
    std::fs::remove_file(&grok).unwrap();
    let rel = std::path::PathBuf::from("../a3t-alpha/memory/grok/alpha");
    std::os::unix::fs::symlink(&rel, &grok).unwrap();
    let out = s.az("alpha", &repo, &["memory", "link", "grok", "--adopt-link"]);
    assert_ok(&out);
    assert_eq!(
        std::fs::read_to_string(home.join("memory/grok/alpha/global/MEMORY.md")).unwrap(),
        "# notes\n"
    );
    write(
        &grok.join("global/later.MD"),
        "{\"password\":\"red blue green yellow\"}\n",
    );
    let out = s.az("alpha", &s.root, &["sync"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("later.MD:1"), "{}", stderr(&out));
    std::fs::remove_file(grok.join("global/later.MD")).unwrap();
    write(
        &grok.join("global/fine.md"),
        "{\"password\":null,\"retry\":true}\n",
    );
    write(&grok.join("global/.gitignore"), "!state.sqlite\n");
    let out = s.az("alpha", &s.root, &["sync"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains(".gitignore"), "{}", stderr(&out));
    std::fs::remove_file(grok.join("global/.gitignore")).unwrap();
    assert_ok(&s.az("alpha", &s.root, &["sync"]));
}

#[test]
fn codex_source_change_protects_existing_store_copy_until_relinked() {
    let s = Sandbox::new();
    s.setup("alpha");
    let repo = myapp(&s, "alpha", "work");
    let home = s.a3t_home("alpha");

    let default_codex = agent_home(&s).join(".codex/memories");
    write(&default_codex.join("MEMORY.md"), "# original\n");
    write(&default_codex.join("old.md"), "# keep me\n");
    assert_ok(&s.az("alpha", &repo, &["memory", "link", "codex"]));
    assert_eq!(
        std::fs::read_to_string(home.join("memory/codex/alpha/old.md")).unwrap(),
        "# keep me\n"
    );

    // Point CODEX_HOME to a different folder with only MEMORY.md (passes shrink guard).
    let alt_codex_home = s.root.join("alt-codex-home");
    write(&alt_codex_home.join("memories/MEMORY.md"), "# alternate\n");

    let mut sync_cmd = s.command(env!("CARGO_BIN_EXE_ag"), "alpha", &s.root, &["sync"]);
    sync_cmd.env("CODEX_HOME", &alt_codex_home);
    let out = sync_cmd.output().unwrap();
    assert_ok(&out);
    assert!(
        stdout(&out).contains("skipped"),
        "expected sync to skip changed Codex source, got: {}",
        stdout(&out)
    );
    assert!(
        home.join("memory/codex/alpha/old.md").is_file(),
        "store copy must be preserved when CODEX_HOME changes"
    );
    assert_eq!(
        std::fs::read_to_string(home.join("memory/codex/alpha/MEMORY.md")).unwrap(),
        "# original\n"
    );

    // Also simulate a pre-upgrade config without memory_copy_source: sync must still skip.
    let cfg_path = home.join("config.toml");
    let cfg_text = std::fs::read_to_string(&cfg_path).unwrap();
    let mut legacy_cfg = String::new();
    let mut skipping = false;
    for line in cfg_text.lines() {
        if line.starts_with('[') {
            skipping = line == "[memory_copy_source]";
        }
        if !skipping {
            legacy_cfg.push_str(line);
            legacy_cfg.push('\n');
        }
    }
    std::fs::write(&cfg_path, legacy_cfg).unwrap();
    let mut legacy_sync = s.command(env!("CARGO_BIN_EXE_ag"), "alpha", &s.root, &["sync"]);
    legacy_sync.env("CODEX_HOME", &alt_codex_home);
    let out = legacy_sync.output().unwrap();
    assert_ok(&out);
    assert!(stdout(&out).contains("skipped"), "{}", stdout(&out));
    assert!(home.join("memory/codex/alpha/old.md").is_file());

    // Explicit `memory link codex` switches to the new source.
    let mut link_cmd = s.command(
        env!("CARGO_BIN_EXE_ag"),
        "alpha",
        &repo,
        &["memory", "link", "codex"],
    );
    link_cmd.env("CODEX_HOME", &alt_codex_home);
    assert_ok(&link_cmd.output().unwrap());
    assert_eq!(
        std::fs::read_to_string(home.join("memory/codex/alpha/MEMORY.md")).unwrap(),
        "# alternate\n"
    );
    assert!(!home.join("memory/codex/alpha/old.md").exists());
}
