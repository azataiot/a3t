use super::guards::unmerged_files;
use super::{Derived, Pass, Signing, git_dir};
use crate::{Error, Result, git};
use std::path::{Path, PathBuf};

// The rule of `git pull --rebase` (builtin/pull.c, get_rebase_newbase_and_upstream),
// so sync replays what git pull would. The tracking ref's reflog marks
// commits the remote once held, so one that the remote withdrew is dropped.
// The fork point is ignored only when it is the merge base of HEAD, the
// fetched commit and itself. With no merge base at all, as after the remote
// restarted from a new root, git keeps the fork point.
fn fork_point(repo: &Path, tracking: &str, fetched: &str) -> Option<String> {
    let fork = git::run(repo, &["merge-base", "--fork-point", tracking, "HEAD"]).ok()?;
    let fork = fork.trim();
    if fork.is_empty() {
        return None;
    }
    match git::run(repo, &["merge-base", "--octopus", "HEAD", fetched, fork]) {
        Ok(base) if base.trim() == fork => None,
        _ => Some(fork.to_string()),
    }
}

// Every form takes the commit that sync already checked, so no second fetch
// can bring in a tree that skipped the checks.
pub(super) fn pull_rebase(
    pass: Pass,
    branch: &str,
    fetched: &str,
    signing: Option<&Signing>,
) -> Result<Pulled> {
    let Pass {
        repo,
        label,
        derived,
        held,
        ..
    } = pass;
    let config = signing.map(Signing::git_config).unwrap_or_default();
    let tracking = format!("refs/remotes/origin/{branch}");
    let upstream = fork_point(repo, &tracking, fetched).unwrap_or_else(|| fetched.to_string());
    let mut taken = Vec::new();
    let mut merged = Vec::new();
    if !git::has_commits(repo) {
        let mut pull: Vec<&str> = config.iter().map(String::as_str).collect();
        pull.extend(["checkout", "--quiet", "-B", branch, fetched]);
        replay_in(repo, repo, &pull, &config, derived, label, &mut taken)?;
    } else if held.is_empty() {
        let mut pull: Vec<&str> = config.iter().map(String::as_str).collect();
        pull.extend(["rebase", "--quiet", "--onto", fetched, &upstream]);
        replay_in(repo, repo, &pull, &config, derived, label, &mut taken)?;
    } else {
        pull_keeping(pass, fetched, &upstream, &config, &mut taken, &mut merged)?;
    }
    // The next fork point is read from this ref's reflog.
    git::run(repo, &["update-ref", "-m", "a3t: sync", &tracking, fetched])?;
    Ok(Pulled { taken, merged })
}

// What a pull did beyond the replay: derived files whose remote side it took,
// and a line for each held file it merged.
pub(super) struct Pulled {
    pub taken: Vec<String>,
    pub merged: Vec<String>,
}

// Runs one step of a pull in `dir`, which is the clone or a worktree of it.
// A stop on a conflict ends with the rebase aborted, so `dir` is as before.
fn replay_in(
    repo: &Path,
    dir: &Path,
    pull: &[&str],
    config: &[String],
    derived: Option<&Derived>,
    label: &str,
    taken: &mut Vec<String>,
) -> Result<()> {
    let failure = match (git::run(dir, pull), derived) {
        (Ok(_), _) => None,
        (Err(e), None) => Some(e),
        (Err(e), Some(derived)) => match take_remote_side(dir, config, derived, taken) {
            Resolution::Resolved => None,
            Resolution::Refused => Some(e),
            Resolution::Failed(next) => Some(next),
        },
    };
    let Some(e) = failure else {
        return Ok(());
    };
    let unmerged = unmerged_files(dir);
    let paths: Vec<String> = git::run_raw(dir, &["diff", "--name-only", "--diff-filter=U", "-z"])
        .unwrap_or_default()
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(String::from)
        .collect();
    let git_dir = git_dir(dir)?;
    if git_dir.join("rebase-merge").exists() || git_dir.join("rebase-apply").exists() {
        let _ = git::run(dir, &["rebase", "--abort"]);
    }
    if unmerged.is_empty() {
        return Err(Error::new(format!("{label}: pull failed: {e}")));
    }
    Err(Error::new(format!(
        "{label}: sync stopped on a conflict in {unmerged}. Nothing was overwritten. Resolve it in {}, then sync again",
        repo.display()
    ))
    .with_paths(paths))
}

// A held file keeps its local edit, so the tree is not clean and a rebase
// in place refuses. The local commits are replayed in a worktree of their
// own. Then `reset --keep` moves the branch: it changes only the files that
// differ between the two commits, and it refuses as a whole when one of them
// has a local edit or is an untracked file. A held file is never overwritten
// and never set aside, and a refused pull leaves the clone as it was.
//
// A file of another project that a scoped sync left out is the exception:
// the remote's edit and this machine's edit are merged in the file itself,
// so the sync of this project goes on. See merge_kept.
fn pull_keeping(
    pass: Pass,
    fetched: &str,
    upstream: &str,
    config: &[String],
    taken: &mut Vec<String>,
    merged: &mut Vec<String>,
) -> Result<()> {
    let Pass {
        repo,
        label,
        derived,
        held,
        mergeable,
        ..
    } = pass;
    let ahead = git::run(repo, &["rev-list", "--count", &format!("{upstream}..HEAD")])?;
    let tip = if ahead.trim() == "0" {
        fetched.to_string()
    } else {
        let replay = Replay::add(repo)?;
        let mut pull: Vec<&str> = config.iter().map(String::as_str).collect();
        pull.extend(["rebase", "--quiet", "--onto", fetched, upstream]);
        replay_in(repo, &replay.dir, &pull, config, derived, label, taken)?;
        git::run(&replay.dir, &["rev-parse", "--verify", "HEAD^{commit}"])?
    };
    let Err(e) = git::run(repo, &["reset", "--quiet", "--keep", &tip]) else {
        return Ok(());
    };
    let changed = git::run_raw(
        repo,
        &["diff", "--name-only", "--no-renames", "-z", "HEAD", &tip],
    )
    .unwrap_or_default();
    let hit: Vec<&str> = changed
        .split('\0')
        .filter(|p| held.iter().any(|h| h == p))
        .collect();
    if hit.is_empty() {
        return Err(Error::new(format!("{label}: pull failed: {e}")));
    }
    if hit.iter().all(|p| mergeable.iter().any(|m| m == p))
        && let Some(lines) = merge_kept(repo, &tip, &hit)?
    {
        // A held line keeps its form, so a session hook passes it on.
        merged.extend(lines.into_iter().map(|line| {
            if line.starts_with(crate::screen::HELD_PREFIX) {
                line
            } else {
                format!("{label}: {line}")
            }
        }));
        return Ok(());
    }
    Err(Error::new(format!(
        "{label}: sync stopped: the remote changed {}, which this sync held back with a local edit. Nothing was pulled and nothing was overwritten. Bring the edit into the remote version by hand, then sync again",
        hit.join(", ")
    )))
}

// The files that a merge left with conflict markers, each path ended by a
// NUL byte as git writes them, in the git folder of the clone. Sync holds
// each one back until its markers are gone, so a file with both sides in it
// never leaves this machine.
pub(super) const MERGE_LEFT: &str = "a3t-merge-left";

// This machine's version of each merged file, kept until every merged file
// is written. A failed write puts them back, and a copy that cannot be put
// back stays here.
const MERGE_BACKUP: &str = "a3t-merge-backup";

// The files that take the union merge of MERGE_ATTRIBUTES. A merge in place
// runs `git merge-file`, which reads no attributes, so it is told here.
fn union_merged(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    path == ".gitignore"
        || (path.ends_with(".md")
            && (parts.first() == Some(&"memory")
                || (parts.len() > 3 && parts[0] == "projects" && parts[2] == "memory")))
}

// Merges the remote's edit of each file into this machine's edit, then moves
// the branch. Each file is read and merged before anything is written. A file
// that is not text, that the remote removed or that is gone here gives None,
// and the clone stays as it was. A merge with conflicts writes both sides
// into the file with git's markers, and the file is held back until they are
// gone: the hold is written before any marker is. A failed move, or a failed
// write of a merged file, puts this machine's version back.
fn merge_kept(repo: &Path, tip: &str, paths: &[&str]) -> Result<Option<Vec<String>>> {
    struct Plan<'a> {
        path: &'a str,
        local: Vec<u8>,
        base: Option<Vec<u8>>,
        merged: Vec<u8>,
        clean: bool,
    }
    let git_dir = git_dir(repo)?;
    let scratch = git_dir.join("a3t-merge");
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch)?;
    let cleanup = Scratch(&scratch);
    let mut plans = Vec::new();
    for &path in paths {
        let Ok(local) = std::fs::read(repo.join(path)) else {
            return Ok(None);
        };
        let base = git::blob(repo, "HEAD", path)?;
        let Some(theirs) = git::blob(repo, tip, path)? else {
            return Ok(None);
        };
        let text = |b: &[u8]| std::str::from_utf8(b).is_ok() && !b.contains(&0);
        if ![&local, base.as_deref().unwrap_or_default(), &theirs]
            .iter()
            .all(|b| text(b))
        {
            return Ok(None);
        }
        let (ours_f, base_f, theirs_f) = (
            cleanup.0.join("ours"),
            cleanup.0.join("base"),
            cleanup.0.join("theirs"),
        );
        std::fs::write(&ours_f, &local)?;
        std::fs::write(&base_f, base.as_deref().unwrap_or_default())?;
        std::fs::write(&theirs_f, &theirs)?;
        let (merged, clean) = git::merge_file(
            repo,
            &ours_f,
            &base_f,
            &theirs_f,
            ["this machine", "last sync", "remote"],
            union_merged(path),
        )?;
        plans.push(Plan {
            path,
            local,
            base,
            merged,
            clean,
        });
    }
    drop(cleanup);
    // Copies of this machine's versions, on disk before any file changes.
    let backup = git_dir.join(MERGE_BACKUP);
    let _ = std::fs::remove_dir_all(&backup);
    std::fs::create_dir_all(&backup)?;
    for (i, plan) in plans.iter().enumerate() {
        std::fs::write(backup.join(i.to_string()), &plan.local)?;
    }
    // The holds come first: a file with markers is never on disk without one.
    let left: Vec<&str> = plans.iter().filter(|p| !p.clean).map(|p| p.path).collect();
    if !left.is_empty() {
        let list = git_dir.join(MERGE_LEFT);
        let mut all = read_merge_left(&list)?;
        for path in left {
            if !all.iter().any(|l| l == path) {
                all.push(path.to_string());
            }
        }
        write_merge_left(&list, &all)?;
    }
    // Puts this machine's version of each file back. A file that cannot be
    // put back keeps its copy in the backup folder, which then stays.
    let put_back = |plans: &[Plan]| -> Vec<String> {
        let mut lost = Vec::new();
        for (i, plan) in plans.iter().enumerate() {
            if std::fs::write(repo.join(plan.path), &plan.local).is_err() {
                lost.push(plan.path.to_string());
            } else {
                let _ = std::fs::remove_file(backup.join(i.to_string()));
            }
        }
        if lost.is_empty() {
            let _ = std::fs::remove_dir_all(&backup);
        }
        lost
    };
    let backup_note = |lost: Vec<String>| {
        if lost.is_empty() {
            String::new()
        } else {
            format!(
                ". This machine's version of {} is in {}, one numbered file each, in the order named",
                lost.join(", "),
                backup.display()
            )
        }
    };
    // Each file goes back to the commit's version, so `reset --keep` sees
    // no local edit and moves the branch.
    for plan in &plans {
        let file = repo.join(plan.path);
        let step = match &plan.base {
            Some(base) => std::fs::write(&file, base),
            None => std::fs::remove_file(&file),
        };
        if let Err(e) = step {
            let note = backup_note(put_back(&plans));
            return Err(Error::io(&file, e).with_note(note));
        }
    }
    // The index still holds the stat of the edited files. A refresh lets git
    // see that each now matches the commit. It exits 1 when other files
    // still differ, which is no failure here.
    let _ = git::run(repo, &["update-index", "-q", "--refresh"]);
    if let Err(e) = git::run(repo, &["reset", "--quiet", "--keep", tip]) {
        let note = backup_note(put_back(&plans));
        return Err(e.with_note(note));
    }
    for (i, plan) in plans.iter().enumerate() {
        let file = repo.join(plan.path);
        if let Err(e) = std::fs::write(&file, &plan.merged) {
            // The branch has moved. The files from this one on hold the
            // remote's version, so this machine's edits go back into them.
            let note = backup_note(put_back(&plans[i..]));
            return Err(Error::io(&file, e).with_note(note));
        }
    }
    let _ = std::fs::remove_dir_all(&backup);
    let mut lines = Vec::new();
    for plan in &plans {
        if plan.clean {
            lines.push(format!(
                "merged the remote's edit of {} into this machine's edit",
                plan.path
            ));
        } else {
            lines.push(format!(
                "{}{}: it changed here and on the remote, so it now holds both, between conflict markers. Keep the lines you want and remove the markers. Sync holds it back until then",
                crate::screen::HELD_PREFIX,
                plan.path
            ));
        }
    }
    Ok(Some(lines))
}

fn read_merge_left(list: &Path) -> Result<Vec<String>> {
    match std::fs::read_to_string(list) {
        Ok(text) => Ok(text
            .split('\0')
            .filter(|p| !p.is_empty())
            .map(String::from)
            .collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(Error::io(list, e)),
    }
}

fn write_merge_left(list: &Path, paths: &[String]) -> Result<()> {
    let mut text = String::new();
    for path in paths {
        text.push_str(path);
        text.push('\0');
    }
    std::fs::write(list, text).map_err(|e| Error::io(list, e))
}

struct Scratch<'a>(&'a Path);

impl Drop for Scratch<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(self.0);
    }
}

// The files of the merge-left list that still hold git's conflict markers.
// A file whose markers are gone, or that is gone itself, leaves the list.
// A list that cannot be read is an error: it may name a file with markers.
pub(super) fn still_marked(repo: &Path, git_dir: &Path) -> Result<Vec<String>> {
    let list = git_dir.join(MERGE_LEFT);
    let listed = read_merge_left(&list)?;
    if listed.is_empty() {
        return Ok(Vec::new());
    }
    let marked: Vec<String> = listed
        .iter()
        .filter(|p| {
            std::fs::read_to_string(repo.join(p)).is_ok_and(|body| {
                body.lines().any(|l| l.starts_with("<<<<<<< "))
                    && body.lines().any(|l| l.starts_with(">>>>>>> "))
            })
        })
        .cloned()
        .collect();
    if marked.is_empty() {
        let _ = std::fs::remove_file(&list);
    } else if marked.len() != listed.len() {
        write_merge_left(&list, &marked)?;
    }
    Ok(marked)
}

// A worktree for the replay of local commits, in the git folder of the
// clone. One that a killed run left is removed first.
struct Replay<'a> {
    repo: &'a Path,
    dir: PathBuf,
}

impl<'a> Replay<'a> {
    fn add(repo: &'a Path) -> Result<Self> {
        let dir = git_dir(repo)?.join("a3t-replay");
        let replay = Replay { repo, dir };
        replay.remove();
        let path = replay.dir.to_string_lossy().into_owned();
        git::run(
            repo,
            &["worktree", "add", "--quiet", "--detach", &path, "HEAD"],
        )?;
        Ok(replay)
    }

    fn remove(&self) {
        let path = self.dir.to_string_lossy();
        let _ = git::run(self.repo, &["worktree", "remove", "--force", &path]);
        let _ = std::fs::remove_dir_all(&self.dir);
        let _ = git::run(self.repo, &["worktree", "prune"]);
    }
}

impl Drop for Replay<'_> {
    fn drop(&mut self) {
        self.remove();
    }
}

enum Resolution {
    Resolved,
    Refused,
    Failed(Error),
}

// Resolves each stop of the rebase whose conflicts all sit in derived files,
// by taking the remote side. Refused leaves the rebase for the caller to
// abort with the conflict it stopped on.
fn take_remote_side(
    repo: &Path,
    config: &[String],
    derived: &Derived,
    taken: &mut Vec<String>,
) -> Resolution {
    let rebasing = || {
        git_dir(repo)
            .is_ok_and(|d| d.join("rebase-merge").exists() || d.join("rebase-apply").exists())
    };
    // A rebase that never started failed for another reason.
    if !rebasing() {
        return Resolution::Refused;
    }
    let mut last = None;
    while rebasing() {
        let paths: Vec<String> =
            git::run_raw(repo, &["diff", "--name-only", "--diff-filter=U", "-z"])
                .unwrap_or_default()
                .split('\0')
                .filter(|p| !p.is_empty())
                .map(String::from)
                .collect();
        if paths.is_empty() {
            return last.map_or(Resolution::Refused, Resolution::Failed);
        }
        if !paths
            .iter()
            .all(|p| (derived.matches)(p) && stages_from_one_path(repo, p) && !renamed(repo, p))
        {
            return Resolution::Refused;
        }
        for path in &paths {
            let step = if stage(repo, path, 2).is_some() {
                git::run(
                    repo,
                    &["--literal-pathspecs", "checkout", "--ours", "--", path],
                )
                .and_then(|_| git::run(repo, &["--literal-pathspecs", "add", "--", path]))
            } else {
                git::run(repo, &["--literal-pathspecs", "rm", "--quiet", "--", path])
            };
            if let Err(e) = step {
                return Resolution::Failed(e);
            }
            taken.push(path.clone());
        }
        let empty = git::run(repo, &["diff", "--cached", "--quiet"]).is_ok();
        let mut next: Vec<&str> = config.iter().map(String::as_str).collect();
        next.extend(["rebase", if empty { "--skip" } else { "--continue" }]);
        // GIT_EDITOR overrides core.editor, so an inherited GIT_EDITOR=false
        // would fail `rebase --continue` unless set in the environment.
        last = git::run_with(repo, &next, &[("GIT_EDITOR", "true")]).err();
        if !rebasing() {
            return last.map_or(Resolution::Resolved, Resolution::Failed);
        }
    }
    Resolution::Resolved
}

// Git can record a rename at the new path, so a stage can hold another
// file's content. Each stage must be what its commit holds at this path:
// the merge base, the remote side, and the commit being applied.
fn stages_from_one_path(repo: &Path, path: &str) -> bool {
    [(1, "REBASE_HEAD^"), (2, "HEAD"), (3, "REBASE_HEAD")]
        .into_iter()
        .all(|(n, commit)| {
            let held = git::run(
                repo,
                &[
                    "rev-parse",
                    "--verify",
                    "--quiet",
                    &format!("{commit}:{path}"),
                ],
            )
            .ok();
            stage(repo, path, n) == held
        })
}

// A rename into or out of the path on either side, as the rebase's merge
// sees it from the parent of the commit being applied. Directory renames
// move a stage to a path its commit does not hold, which
// stages_from_one_path catches.
fn renamed(repo: &Path, path: &str) -> bool {
    ["HEAD", "REBASE_HEAD"].into_iter().any(|side| {
        let Ok(changes) = git::run_raw(
            repo,
            &[
                "diff",
                "--no-ext-diff",
                "--name-status",
                "-M",
                "-l0",
                "-z",
                "REBASE_HEAD^",
                side,
            ],
        ) else {
            return true;
        };
        let mut fields = changes.split('\0').filter(|f| !f.is_empty());
        while let Some(status) = fields.next() {
            if status.starts_with(['R', 'C']) {
                let (from, to) = (fields.next(), fields.next());
                if from == Some(path) || to == Some(path) {
                    return true;
                }
            } else {
                fields.next();
            }
        }
        false
    })
}

fn stage(repo: &Path, path: &str, n: u8) -> Option<String> {
    let listed = git::run_raw(
        repo,
        &["--literal-pathspecs", "ls-files", "-u", "-z", "--", path],
    )
    .ok()?;
    listed.split('\0').find_map(|entry| {
        let (meta, name) = entry.split_once('\t')?;
        let mut fields = meta.split(' ');
        let (_mode, id, number) = (fields.next()?, fields.next()?, fields.next()?);
        (name == path && number == n.to_string()).then(|| id.to_string())
    })
}
