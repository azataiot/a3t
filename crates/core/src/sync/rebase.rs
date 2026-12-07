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
) -> Result<Vec<String>> {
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
    if !git::has_commits(repo) {
        let mut pull: Vec<&str> = config.iter().map(String::as_str).collect();
        pull.extend(["checkout", "--quiet", "-B", branch, fetched]);
        replay_in(repo, repo, &pull, &config, derived, label, &mut taken)?;
    } else if held.is_empty() {
        let mut pull: Vec<&str> = config.iter().map(String::as_str).collect();
        pull.extend(["rebase", "--quiet", "--onto", fetched, &upstream]);
        replay_in(repo, repo, &pull, &config, derived, label, &mut taken)?;
    } else {
        pull_keeping(pass, fetched, &upstream, &config, &mut taken)?;
    }
    // The next fork point is read from this ref's reflog.
    git::run(repo, &["update-ref", "-m", "a3t: sync", &tracking, fetched])?;
    Ok(taken)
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
    )))
}

// A held file keeps its local edit, so the tree is not clean and a rebase
// in place refuses. The local commits are replayed in a worktree of their
// own. Then `reset --keep` moves the branch: it changes only the files that
// differ between the two commits, and it refuses as a whole when one of them
// has a local edit or is an untracked file. A held file is never overwritten
// and never set aside, and a refused pull leaves the clone as it was.
fn pull_keeping(
    pass: Pass,
    fetched: &str,
    upstream: &str,
    config: &[String],
    taken: &mut Vec<String>,
) -> Result<()> {
    let Pass {
        repo,
        label,
        derived,
        held,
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
    Err(Error::new(format!(
        "{label}: sync stopped: the remote changed {}, which this sync held back with a local edit. Nothing was pulled and nothing was overwritten. Bring the edit into the remote version by hand, then sync again",
        hit.join(", ")
    )))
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
