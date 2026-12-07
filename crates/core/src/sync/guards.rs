use super::{OPERATIONS, git_dir};
use crate::{Error, Result, git};
use std::path::Path;

pub(super) fn refuse_unfinished(repo: &Path, label: &str) -> Result<()> {
    let unmerged = unmerged_files(repo);
    if !unmerged.is_empty() {
        return Err(Error::new(format!(
            "{label}: unresolved conflicts in {unmerged}. Resolve them in {}, then sync again",
            repo.display()
        )));
    }
    let git_dir = git_dir(repo)?;
    if let Some(op) = OPERATIONS.iter().find(|op| git_dir.join(op).exists()) {
        return Err(Error::new(format!(
            "{label}: a git operation is in progress ({op}) in {}. Finish or abort it, then sync again",
            repo.display()
        )));
    }
    Ok(())
}

// The store and the vault are a3t's own repos. A staged or modified tracked
// file outside a3t's paths means someone worked in git by hand, so sync stops
// instead of guessing how to carry that work through a commit and a rebase.
pub(super) fn refuse_foreign_changes(repo: &Path, owned: &[&str], label: &str) -> Result<()> {
    let status = git::run_raw(
        repo,
        &["status", "--porcelain=v1", "-z", "--untracked-files=no"],
    )?;
    let mut foreign = Vec::new();
    let mut entries = status.split('\0').filter(|e| !e.is_empty());
    while let Some(entry) = entries.next() {
        let (code, path) = entry.split_at(3.min(entry.len()));
        let mut paths = vec![path.to_string()];
        if (code.starts_with('R') || code.starts_with('C'))
            && let Some(source) = entries.next()
        {
            paths.push(source.to_string());
        }
        foreign.extend(paths.into_iter().filter(|p| !is_owned(p, owned)));
    }
    if foreign.is_empty() {
        return Ok(());
    }
    Err(Error::new(format!(
        "{label}: changes outside a3t's folders in {}: {}. Commit or undo them by hand, then sync again",
        repo.display(),
        foreign.join(", ")
    )))
}

fn is_owned(path: &str, owned: &[&str]) -> bool {
    owned
        .iter()
        .any(|o| path == *o || path.starts_with(&format!("{o}/")))
}

pub(super) fn unmerged_files(repo: &Path) -> String {
    git::run(repo, &["diff", "--name-only", "--diff-filter=U"])
        .unwrap_or_default()
        .replace('\n', ", ")
}

// The web view serves the store. A symlink in it could point the server
// outside the store, and a disk that folds case or Unicode makes any folder
// name a possible alias of a served one, so the store carries no symlink.
// A submodule would bring in a tree that this check never reads.
#[derive(Clone, Copy, PartialEq)]
pub enum Links {
    Refuse,
    Carry,
}

pub(super) fn refuse_links(
    repo: &Path,
    listing: &[&str],
    links: Links,
    label: &str,
    whose: &str,
) -> Result<()> {
    if links == Links::Carry {
        return Ok(());
    }
    let mut args = listing.to_vec();
    args.push("-z");
    refuse_listed_links(&git::run(repo, &args)?, label, whose)
}

pub(super) fn refuse_listed_links(out: &str, label: &str, whose: &str) -> Result<()> {
    let found: Vec<&str> = out
        .split('\0')
        .filter(|entry| entry.starts_with("120000 ") || entry.starts_with("160000 "))
        .filter_map(|entry| entry.split_once('\t').map(|(_, path)| path))
        .collect();
    if found.is_empty() {
        return Ok(());
    }
    Err(Error::new(format!(
        "{label}: {whose} a symlink or a submodule, so nothing was synced: {}. Replace it with the files themselves",
        found.join(", ")
    )))
}

// The commit takes tracked files from the working tree, so a file that git
// tracks in a machine-only folder would leave this machine with it. Sync
// does not untrack it: the deletion would remove it on the other machines.
pub(super) fn refuse_machine_only(
    index: &str,
    machine_only: &[&str],
    repo: &Path,
    label: &str,
) -> Result<()> {
    let tracked: Vec<&str> = index
        .split('\0')
        .filter_map(|entry| entry.split_once('\t').map(|(_, path)| path))
        .filter(|path| machine_only.iter().any(|p| glob_holds(p, path)))
        .collect();
    if tracked.is_empty() {
        return Ok(());
    }
    Err(Error::new(format!(
        "{label}: git tracks files that stay on this machine, so nothing was synced: {}. In {}, untrack each with `git rm --cached` and commit that, then sync again",
        tracked.join(", "),
        repo.display()
    )))
}

// True when `path` is inside a folder that `pattern` names. Each `*` stands
// for one whole path segment, as in a glob pathspec.
pub(super) fn glob_holds(pattern: &str, path: &str) -> bool {
    let wanted: Vec<&str> = pattern.split('/').collect();
    let parts: Vec<&str> = path.split('/').collect();
    parts.len() > wanted.len() && wanted.iter().zip(&parts).all(|(w, p)| *w == "*" || w == p)
}

// Each step that stages, compares or commits leaves out the machine-only
// folders and the held paths. The held paths can be many, so every list of
// pathspecs goes to git on its input, one per NUL. A held path is literal:
// a name with `*`, `[` or a leading `:` names only itself.
pub(super) fn pathspecs<'a>(
    positive: impl IntoIterator<Item = &'a str>,
    machine_only: &[&str],
    held: &[String],
) -> Vec<u8> {
    let mut list: Vec<String> = positive
        .into_iter()
        .map(|p| format!(":(literal){p}"))
        .collect();
    list.extend(
        machine_only
            .iter()
            .map(|p| format!(":(exclude,glob){p}/**")),
    );
    list.extend(held.iter().map(|p| format!(":(exclude,literal){p}")));
    let mut bytes = Vec::new();
    for spec in list {
        bytes.extend(spec.as_bytes());
        bytes.push(0);
    }
    bytes
}

pub(super) const FROM_INPUT: [&str; 2] = ["--pathspec-from-file=-", "--pathspec-file-nul"];

// A held path that the owner or an earlier run staged leaves the index. The
// working file stays as it is, and a second run changes nothing.
pub(super) fn unstage(repo: &Path, held: &[String]) -> Result<()> {
    if held.is_empty() {
        return Ok(());
    }
    let mut list = Vec::new();
    for path in held {
        list.extend(format!(":(literal){path}").as_bytes());
        list.push(0);
    }
    let mut args = if git::has_commits(repo) {
        vec!["reset", "--quiet"]
    } else {
        vec!["rm", "--cached", "--quiet", "--ignore-unmatch"]
    };
    args.extend(FROM_INPUT);
    git::run_input(repo, &args, &list)?;
    Ok(())
}
