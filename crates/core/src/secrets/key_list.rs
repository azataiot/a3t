use super::store::{self, Kind, Layer};
use crate::{Error, Home, Result, git};
use std::collections::BTreeSet;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

// The store keeps each project's secret names, never a value, so a machine
// with no vault, such as the web server, can show which keys exist.
pub const FILE: &str = "secrets.txt";

pub struct KeyList {
    pub names: Vec<String>,
    pub malformed: usize,
}

pub fn path(home: &Home, project: &str) -> PathBuf {
    home.project(project).join(FILE)
}

pub fn from_vault(home: &Home, project: &str) -> Result<Vec<String>> {
    let mut names = BTreeSet::new();
    for env in store::environments(home, project)? {
        let dir = Layer::Project {
            project: project.to_string(),
            env,
        }
        .dir(home);
        for name in store::names(&dir)? {
            if store::current(&dir.join(&name))?.is_some_and(|v| v.kind != Kind::Deleted) {
                names.insert(name);
            }
        }
    }
    Ok(names.into_iter().collect())
}

// Only sync writes the lists, after the vault merge, so a list never shows
// one Mac's older view and two Macs never add the same file apart.
pub fn rebuild(home: &Home) -> Result<Vec<String>> {
    let mut projects: BTreeSet<String> = store::projects(home)?.into_iter().collect();
    for project in crate::docs::projects(home)? {
        if std::fs::symlink_metadata(path(home, &project)).is_ok() {
            projects.insert(project);
        }
    }
    let mut changed = Vec::new();
    for project in projects {
        crate::docs::check_part(&project)?;
        if write(home, &project, &from_vault(home, &project)?)? {
            changed.push(project);
        }
    }
    Ok(changed)
}

// A line that is not a key name may hold a value, so sync refuses the list
// before the store pass can push it. Git commits every folder under
// projects, so every folder is screened, also one that is no project name.
pub fn screen(home: &Home) -> Result<()> {
    real_folder(&home.projects())?;
    let entries = match std::fs::read_dir(home.projects()) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    let mut bad = Vec::new();
    for entry in entries {
        let dir = entry?.path();
        if !std::fs::symlink_metadata(&dir)?.is_dir() {
            continue;
        }
        let file = dir.join(FILE);
        if plain_file(&file)?.is_some_and(|text| parse(&text).malformed > 0) {
            let shown = file.strip_prefix(&home.root).unwrap_or(&file);
            bad.push(shown.display().to_string());
        }
    }
    refuse(&bad, "nothing was synced. Delete the file, then sync again")
}

// The working tree can be clean while an older commit that never reached
// the remote still holds a bad line, so every commit to push is read too.
// Whole trees, not changes: a merge can keep a list that only one parent
// changed. The name is matched in any case, as macOS opens it, and each
// list is read by its blob id, so no path needs to be valid text.
pub fn screen_outgoing(repo: &Path, base: Option<&str>, tip: &str) -> Result<()> {
    let range = base.map_or(tip.to_string(), |b| format!("{b}..{tip}"));
    let mut seen = BTreeSet::new();
    let mut bad = Vec::new();
    for commit in git::run(repo, &["rev-list", &range])?.lines() {
        let tree = git::run_raw(repo, &["ls-tree", "-r", "-z", commit])?;
        for entry in tree.split('\0') {
            let Some((head, file)) = entry.split_once('\t') else {
                continue;
            };
            let is_list = is_list_path(file);
            let Some(blob) = head.split(' ').nth(2) else {
                continue;
            };
            if !is_list || !seen.insert(blob.to_string()) {
                continue;
            }
            if parse(&git::run_raw(repo, &["cat-file", "blob", blob])?).malformed > 0 {
                bad.push(format!(
                    "{file} in commit {}",
                    &commit[..commit.len().min(12)]
                ));
            }
        }
    }
    refuse(
        &bad,
        "nothing was pushed. Drop or fix that commit, then sync again",
    )
}

// projects/<name>/secrets.txt in any case, as macOS opens it.
pub fn is_list_path(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    parts.len() == 3
        && parts[0].eq_ignore_ascii_case("projects")
        && parts[2].eq_ignore_ascii_case(FILE)
}

fn refuse(bad: &[String], then: &str) -> Result<()> {
    if bad.is_empty() {
        return Ok(());
    }
    Err(Error::new(format!(
        "a key list holds a line that is not a key name, so {then}. \
         A machine with a vault writes the list again: {}",
        bad.join(", ")
    )))
}

fn write(home: &Home, project: &str, names: &[String]) -> Result<bool> {
    let wanted = (!names.is_empty()).then(|| format!("{}\n", names.join("\n")));
    if plain_text(home, project)? == wanted {
        return Ok(false);
    }
    let path = path(home, project);
    match wanted {
        None => std::fs::remove_file(&path)?,
        Some(text) => {
            std::fs::create_dir_all(home.project(project))?;
            plain_text(home, project)?;
            std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&path)?
                .write_all(text.as_bytes())?;
        }
    }
    Ok(true)
}

// Only lines that are valid secret names reach the caller. The others are
// counted, never shown.
pub fn read(home: &Home, project: &str) -> Result<KeyList> {
    Ok(parse(&plain_text(home, project)?.unwrap_or_default()))
}

fn parse(text: &str) -> KeyList {
    let mut names = BTreeSet::new();
    let mut malformed = 0;
    for line in text.lines() {
        if store::check_name(line).is_ok() {
            names.insert(line.to_string());
        } else {
            malformed += 1;
        }
    }
    KeyList {
        names: names.into_iter().collect(),
        malformed,
    }
}

// A symlink at the list or on the way to it would send a write, a removal
// or a read outside the store.
fn plain_text(home: &Home, project: &str) -> Result<Option<String>> {
    real_folder(&home.projects())?;
    real_folder(&home.project(project))?;
    plain_file(&path(home, project))
}

fn plain_file(path: &Path) -> Result<Option<String>> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
        Ok(meta) if !meta.is_file() => Err(Error::new(format!(
            "{} is not a plain file",
            path.display()
        ))),
        Ok(_) => Ok(Some(std::fs::read_to_string(path)?)),
    }
}

fn real_folder(dir: &Path) -> Result<()> {
    match std::fs::symlink_metadata(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
        Ok(meta) if !meta.is_dir() => Err(Error::new(format!(
            "{} is not a plain folder",
            dir.display()
        ))),
        Ok(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("a3t-key-list-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_symlinked_list_or_project_folder_is_never_written() {
        let root = scratch("links");
        let outside = root.join("outside.txt");
        std::fs::write(&outside, "keep\n").unwrap();
        let home = Home {
            root: root.join("store"),
        };
        std::fs::create_dir_all(home.project("app")).unwrap();
        std::os::unix::fs::symlink(&outside, path(&home, "app")).unwrap();
        assert!(write(&home, "app", &["A_KEY".to_string()]).is_err());
        assert!(write(&home, "app", &[]).is_err());

        std::os::unix::fs::symlink(&root, home.project("other")).unwrap();
        std::fs::write(root.join(FILE), "keep\n").unwrap();
        assert!(write(&home, "other", &[]).is_err());
        assert!(read(&home, "other").is_err());

        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "keep\n");
        assert_eq!(std::fs::read_to_string(root.join(FILE)).unwrap(), "keep\n");
        let _ = std::fs::remove_dir_all(&root);
    }
}
