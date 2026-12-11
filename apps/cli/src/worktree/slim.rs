// `ag wt slim`, `pin`, `unpin` and `warm`: free the disk space that kept
// worktrees hold in build and dependency folders, keep chosen worktrees out
// of it, and restore a slimmed worktree's dependencies when work resumes.
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

use anyhow::Context;
use clap::Args;
use clap_complete::ArgValueCandidates;
use serde_json::{Value, json};

use ag_core::worktree::{self as wt, slim};

use super::config::{Layer, parse_age};
use super::output::{Output, failure};
use super::{complete, current, render, resolve_target, settings};

#[derive(Args)]
pub struct SlimArgs {
    #[arg(
        value_name = "TARGET",
        add = ArgValueCandidates::new(complete::pattern_candidates),
        help = "The worktree to slim, by exact name, branch, or path"
    )]
    target: Option<String>,
    #[arg(
        long,
        conflicts_with_all = ["target", "all_repos"],
        help = "Slim every kept worktree of this repository"
    )]
    all: bool,
    #[arg(
        long,
        conflicts_with = "target",
        help = "Slim every kept worktree of each repository found where worktrees go"
    )]
    all_repos: bool,
    #[arg(
        long,
        value_name = "AGE",
        help = "With --all or --all-repos, only worktrees git last saw work in this long ago, such as 7d"
    )]
    older_than: Option<String>,
    #[arg(
        long = "dir",
        value_name = "NAME",
        help = "Also delete this ignored folder, a name or a path from the worktree root; repeatable"
    )]
    dirs: Vec<String>,
    #[arg(long, help = "Delete; without it slim only shows what it would delete")]
    yes: bool,
}

#[derive(Args)]
pub struct MarkArgs {
    #[arg(
        value_name = "TARGET",
        add = ArgValueCandidates::new(complete::pattern_candidates),
        help = "The worktree, by exact name, branch, or path; default the current one"
    )]
    target: Option<String>,
}

pub fn slim(args: SlimArgs, output: &mut Output) -> anyhow::Result<()> {
    let cwd = std::env::current_dir().context("cannot read the current directory")?;
    let older_than = args
        .older_than
        .as_deref()
        .map(|age| parse_age(age).map_err(|error| format!("--older-than: {error}")))
        .transpose()
        .map_err(anyhow::Error::msg)?;
    let repos = if args.all_repos {
        repositories(&cwd)?
    } else {
        vec![wt::list(&cwd)?]
    };
    let chosen: Option<PathBuf> = match &args.target {
        Some(target) => Some(resolve_target(&repos[0], &cwd, target)?.path.clone()),
        None if args.all || args.all_repos => None,
        None => {
            return Err(failure(
                "invalid_arguments",
                "name a worktree to slim, or give --all or --all-repos",
                json!({}),
            ));
        }
    };
    let now = SystemTime::now();
    let mut done = Vec::new();
    let mut skipped = Vec::new();
    let mut total = 0;
    for worktrees in &repos {
        let current = current::current_index(worktrees, &cwd);
        for (index, worktree) in worktrees.iter().enumerate() {
            if chosen.as_ref().is_some_and(|path| path != &worktree.path) {
                continue;
            }
            let settings = settings(Layer::default(), &worktree.path)
                .map_err(|message| failure("invalid_configuration", message, json!({})))?;
            let age = chosen
                .is_none()
                .then_some(older_than.or(settings.slim_older_than))
                .flatten();
            let reason = refusal(worktrees, index, current, age, now);
            if let Some(reason) = reason {
                if chosen.is_some() {
                    return Err(failure(
                        "unsafe_slim",
                        format!(
                            "refusing to slim {}: {}",
                            worktree.path.display(),
                            reason.replace('_', " ")
                        ),
                        json!({"reason": reason, "path": worktree.path.to_string_lossy()}),
                    ));
                }
                skipped.push(json!({"path": worktree.path.to_string_lossy(), "branch": worktree.branch, "reason": reason}));
                continue;
            }
            let mut dirs = settings.slim_dirs.clone();
            dirs.extend(args.dirs.iter().cloned());
            let keep = kept(
                &worktrees[0].path,
                &worktree.path,
                &settings.worktree_include,
            )?;
            let entries = slim::candidates(
                &worktree.path,
                &slim::Rules {
                    dirs: &dirs,
                    exclude: &settings.slim_exclude,
                    keep: &keep,
                },
            )?;
            if entries.is_empty() {
                skipped.push(json!({"path": worktree.path.to_string_lossy(), "branch": worktree.branch, "reason": "nothing_to_slim"}));
                continue;
            }
            if args.yes {
                slim::delete(&worktree.path, &entries)?;
            }
            let bytes: u64 = entries.iter().map(|entry| entry.bytes).sum();
            total += bytes;
            done.push((worktree, entries, bytes));
        }
    }
    output.data = json!({
        "dry_run": !args.yes,
        "bytes": total,
        "worktrees": done.iter().map(|(worktree, entries, bytes)| json!({
            "path": worktree.path.to_string_lossy(),
            "branch": worktree.branch,
            "bytes": bytes,
            "entries": entries.iter().map(|entry| json!({"path": entry.path.to_string_lossy(), "bytes": entry.bytes})).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "skipped": skipped,
    });
    if !output.json {
        print_slim(&done, &skipped, total, args.yes);
    }
    Ok(())
}

// Why a worktree is left alone, if it is.
fn refusal(
    worktrees: &[wt::Worktree],
    index: usize,
    current: Option<usize>,
    older_than: Option<Duration>,
    now: SystemTime,
) -> Option<&'static str> {
    let worktree = &worktrees[index];
    if index == 0 {
        Some("main_worktree")
    } else if Some(index) == current {
        Some("current_worktree")
    } else if worktree.bare {
        Some("bare_worktree")
    } else if worktree.prunable.is_some() {
        Some("prunable_worktree")
    } else if worktree.locked.is_some() {
        Some("locked_worktree")
    } else if slim::pinned(&worktree.path) {
        Some("pinned_worktree")
    } else if let Some(age) = older_than
        && slim::last_active(&worktree.path)
            .ok()
            .and_then(|active| now.duration_since(active).ok())
            .is_none_or(|since| since < age)
    {
        Some("recently_active")
    } else {
        None
    }
}

// The ignored files that the include file copies into a worktree: they
// were put there on purpose, so slim keeps them and the folders they are in.
fn kept(main: &Path, worktree: &Path, include: &str) -> anyhow::Result<Vec<PathBuf>> {
    if include.is_empty() {
        return Ok(Vec::new());
    }
    Ok(wt::included_files(worktree, &main.join(include))?)
}

// The worktrees of every repository that has one where new worktrees go:
// the folder of the path template before its first placeholder.
fn repositories(cwd: &Path) -> anyhow::Result<Vec<Vec<wt::Worktree>>> {
    let settings = settings(Layer::default(), cwd)
        .map_err(|message| failure("invalid_configuration", message, json!({})))?;
    let home = std::env::home_dir();
    let Some(root) = template_root(&settings.worktree_path, home.as_deref()) else {
        return Err(failure(
            "invalid_configuration",
            format!(
                "cannot tell where worktrees go from {}",
                settings.worktree_path
            ),
            json!({}),
        ));
    };
    let mut seen = std::collections::BTreeSet::new();
    let mut repos = Vec::new();
    for dir in linked_worktrees(&root, 3) {
        let Ok(common) = slim::common_dir(&dir) else {
            continue;
        };
        if seen.insert(common) {
            repos.push(wt::list(&dir)?);
        }
    }
    Ok(repos)
}

fn template_root(template: &str, home: Option<&Path>) -> Option<PathBuf> {
    let fixed = &template[..template.find('{').unwrap_or(template.len())];
    let fixed = match fixed.strip_prefix("~/") {
        Some(rest) => home?.join(rest),
        None if fixed.is_empty() => return None,
        None => PathBuf::from(fixed),
    };
    let root = if fixed.as_os_str().to_string_lossy().ends_with('/') {
        fixed
    } else {
        fixed.parent()?.to_path_buf()
    };
    root.is_absolute().then_some(root)
}

// Folders up to `depth` levels down that are linked worktrees: their `.git`
// is a file. Links are not followed.
fn linked_worktrees(root: &Path, depth: usize) -> Vec<PathBuf> {
    let Ok(children) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for child in children.filter_map(Result::ok) {
        let path = child.path();
        if !child.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        if path
            .join(".git")
            .symlink_metadata()
            .is_ok_and(|meta| meta.is_file())
        {
            found.push(path);
        } else if depth > 1 {
            found.extend(linked_worktrees(&path, depth - 1));
        }
    }
    found.sort();
    found
}

fn print_slim(
    done: &[(&wt::Worktree, Vec<slim::Entry>, u64)],
    skipped: &[Value],
    total: u64,
    yes: bool,
) {
    let home = std::env::home_dir();
    for (worktree, entries, bytes) in done {
        let parts: Vec<String> = entries
            .iter()
            .map(|entry| format!("{} {}", entry.path.display(), size(entry.bytes)))
            .collect();
        println!(
            "{}  {}  {}",
            render::home_shortened(&worktree.path, home.as_deref()),
            size(*bytes),
            parts.join(", ")
        );
    }
    for skip in skipped {
        let path = skip["path"].as_str().unwrap_or_default();
        let reason = skip["reason"]
            .as_str()
            .unwrap_or_default()
            .replace('_', " ");
        eprintln!(
            "skipped {}: {reason}",
            render::home_shortened(Path::new(path), home.as_deref())
        );
    }
    if done.is_empty() {
        eprintln!("nothing to slim");
    } else if yes {
        eprintln!("freed {}", size(total));
    } else {
        eprintln!("would free {}; run again with --yes to delete", size(total));
    }
}

// A size for people, in powers of 1024.
pub fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

pub fn pin(args: MarkArgs, pinned: bool, output: &mut Output) -> anyhow::Result<()> {
    let worktree = target_or_current(args.target.as_deref())?;
    slim::set_pinned(&worktree.path, pinned)?;
    output.data = json!({"path": worktree.path.to_string_lossy(), "branch": worktree.branch, "pinned": pinned});
    if !output.json {
        println!("{}", worktree.path.display());
    }
    Ok(())
}

pub fn warm(args: MarkArgs, output: &mut Output) -> anyhow::Result<()> {
    let worktree = target_or_current(args.target.as_deref())?;
    let settings = settings(Layer::default(), &worktree.path)
        .map_err(|message| failure("invalid_configuration", message, json!({})))?;
    let commands: Vec<(String, Command)> = match &settings.warm {
        Some(lines) => lines
            .iter()
            .map(|line| (line.clone(), shell(line)))
            .collect(),
        None => slim::warm_commands(&worktree.path)
            .into_iter()
            .map(|words| {
                let mut command = Command::new(words[0]);
                command.args(&words[1..]);
                (words.join(" "), command)
            })
            .collect(),
    };
    output.data =
        json!({"path": worktree.path.to_string_lossy(), "branch": worktree.branch, "ran": []});
    if commands.is_empty() && !output.json {
        eprintln!("nothing to warm: no lockfile found and no [git.worktree.slim] warm");
    }
    for (line, mut command) in commands {
        if !output.json {
            eprintln!("running {line}");
        }
        // The commands' own output goes to stderr so that stdout stays the
        // path, or the JSON envelope.
        let status = command
            .current_dir(&worktree.path)
            .stdin(Stdio::null())
            .stdout(Stdio::from(std::io::stderr()))
            .status()
            .map_err(|error| {
                failure(
                    "warm_failed",
                    format!("cannot run {line}: {error}"),
                    json!({"command": line}),
                )
            })?;
        if !status.success() {
            return Err(failure(
                "warm_failed",
                format!("{line} failed with {status}"),
                json!({"command": line, "exit_code": status.code()}),
            ));
        }
        output.data["ran"]
            .as_array_mut()
            .expect("ran initialized")
            .push(json!(line));
    }
    slim::clear_slimmed(&worktree.path)?;
    if !output.json {
        println!("{}", worktree.path.display());
    }
    Ok(())
}

#[cfg(unix)]
fn shell(line: &str) -> Command {
    let mut command = Command::new("sh");
    command.arg("-c").arg(line);
    command
}

#[cfg(not(unix))]
fn shell(line: &str) -> Command {
    let mut command = Command::new("cmd");
    command.arg("/C").arg(line);
    command
}

fn target_or_current(target: Option<&str>) -> anyhow::Result<wt::Worktree> {
    let cwd = std::env::current_dir().context("cannot read the current directory")?;
    let worktrees = wt::list(&cwd)?;
    match target {
        Some(target) => Ok(resolve_target(&worktrees, &cwd, target)?.clone()),
        None => current::current_index(&worktrees, &cwd)
            .map(|index| worktrees[index].clone())
            .ok_or_else(|| anyhow::anyhow!("not inside a worktree")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_in_powers_of_1024() {
        assert_eq!(size(0), "0 B");
        assert_eq!(size(1023), "1023 B");
        assert_eq!(size(1536), "1.5 KiB");
        assert_eq!(size(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }

    #[test]
    fn the_root_is_the_template_before_its_first_placeholder() {
        let home = Path::new("/home/user");
        assert_eq!(
            template_root("~/.worktrees/{repo}/{name}", Some(home)),
            Some(PathBuf::from("/home/user/.worktrees/"))
        );
        assert_eq!(
            template_root("/srv/wt-{repo}/{name}", Some(home)),
            Some(PathBuf::from("/srv"))
        );
        assert_eq!(template_root("{name}", Some(home)), None);
        assert_eq!(template_root("../{name}", Some(home)), None);
    }
}
