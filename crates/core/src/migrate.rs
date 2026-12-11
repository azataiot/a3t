// `ag migrate` moves a setup from the former names to ag. It only ever
// adds or renames: the content of `az.toml` stays whole under its new
// name, or stays in place beside a copy, and the `az` command stays.
use crate::project::{CONFIG_FILE, LEGACY_CONFIG_FILE};
use crate::update::{LEGACY_NAME, NAME};
use crate::{Error, Project, Result};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    // `git mv` for a tracked file, a plain rename for another.
    RenameConfig {
        from: PathBuf,
        to: PathBuf,
        tracked: bool,
    },
    CopyConfig {
        from: PathBuf,
        to: PathBuf,
    },
    // A link named `ag` beside the `az` that runs.
    LinkCommand {
        link: PathBuf,
        target: String,
    },
}

#[derive(Debug, Default)]
pub struct Plan {
    pub steps: Vec<Step>,
    // What migrate leaves to the owner, such as an `az.toml` that an
    // `ag.toml` beside it hides.
    pub notes: Vec<String>,
}

impl Step {
    pub fn describe(&self) -> String {
        match self {
            Step::RenameConfig { from, to, tracked } => format!(
                "rename {} to {}{}",
                from.display(),
                to.display(),
                if *tracked { " with git mv" } else { "" }
            ),
            Step::CopyConfig { from, to } => format!(
                "copy {} to {}, and keep {}",
                from.display(),
                to.display(),
                from.display()
            ),
            Step::LinkCommand { link, target } => {
                format!("link {} to {target}", link.display())
            }
        }
    }
}

// `exe` is the path that the command runs from, as it was called.
pub fn plan(cwd: &Path, exe: Option<&Path>, keep: bool) -> Result<Plan> {
    let mut plan = Plan::default();
    match Project::find_optional(cwd)? {
        None => plan.notes.push(format!(
            "no {CONFIG_FILE} or {LEGACY_CONFIG_FILE} in {} or any parent folder: no project file to move",
            cwd.display()
        )),
        Some(project) if project.is_legacy() => {
            let from = project.file.clone();
            let to = project.root.join(CONFIG_FILE);
            plan.steps.push(if keep {
                Step::CopyConfig { from, to }
            } else {
                let tracked = is_tracked(&project.root, LEGACY_CONFIG_FILE);
                Step::RenameConfig { from, to, tracked }
            });
        }
        Some(project) => {
            plan.notes.extend(project.file_notice());
        }
    }
    if let Some(step) = exe.and_then(link_step) {
        plan.steps.push(step);
    }
    Ok(plan)
}

fn link_step(exe: &Path) -> Option<Step> {
    let name = exe.file_name()?.to_str()?;
    if name != LEGACY_NAME {
        return None;
    }
    let link = exe.with_file_name(NAME);
    std::fs::symlink_metadata(&link)
        .is_err()
        .then(|| Step::LinkCommand {
            link,
            target: LEGACY_NAME.to_string(),
        })
}

fn is_tracked(root: &Path, file: &str) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "--error-unmatch", "--", file])
        .output()
        .is_ok_and(|out| out.status.success())
}

pub fn apply(plan: &Plan) -> Result<Vec<String>> {
    let mut done = Vec::new();
    for step in &plan.steps {
        match step {
            Step::RenameConfig { from, to, tracked } => rename(from, to, *tracked)?,
            Step::CopyConfig { from, to } => copy(from, to)?,
            Step::LinkCommand { link, target } => {
                std::os::unix::fs::symlink(target, link).map_err(|e| Error::io(link, e))?
            }
        }
        done.push(step.describe());
    }
    Ok(done)
}

fn refuse_existing(to: &Path) -> Result<()> {
    if std::fs::symlink_metadata(to).is_ok() {
        return Err(Error::conflict(format!(
            "{} exists, so nothing was changed",
            to.display()
        )));
    }
    Ok(())
}

fn rename(from: &Path, to: &Path, tracked: bool) -> Result<()> {
    refuse_existing(to)?;
    if tracked {
        let root = from.parent().unwrap_or(Path::new("."));
        let out = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["mv", "--", LEGACY_CONFIG_FILE, CONFIG_FILE])
            .output()
            .map_err(|e| Error::new(format!("cannot run git: {e}")))?;
        if !out.status.success() {
            return Err(Error::new(format!(
                "git mv {LEGACY_CONFIG_FILE} {CONFIG_FILE} failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )));
        }
        return Ok(());
    }
    // A hard link refuses a name that exists, so a file that appears in the
    // meantime is never replaced. The old name goes only once the new one
    // holds the file.
    std::fs::hard_link(from, to).map_err(|e| Error::io(to, e))?;
    std::fs::remove_file(from).map_err(|e| Error::io(from, e))
}

fn copy(from: &Path, to: &Path) -> Result<()> {
    let bytes = std::fs::read(from).map_err(|e| Error::io(from, e))?;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => {
                Error::conflict(format!("{} exists, so nothing was changed", to.display()))
            }
            _ => Error::io(to, e),
        })?;
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .map_err(|e| Error::io(to, e))
}

// The one-line notice for a name that still works but is on its way out.
pub fn command_notice(invoked: &str) -> String {
    format!(
        "note: {invoked} is the former name of {NAME} and will go in a later release. Run `{invoked} migrate` to switch this machine and project to {NAME}"
    )
}

pub fn config_notice(project: &Project, invoked: &str) -> Option<String> {
    project.is_legacy().then(|| {
        format!(
            "note: {} uses the former name {LEGACY_CONFIG_FILE}. Run `{invoked} migrate` to rename it to {CONFIG_FILE}",
            project.root.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs_util::unique_tag;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ag-migrate-{name}-{}", unique_tag()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const TEXT: &str = "[project]\nname = \"myapp\"\n";

    #[test]
    fn a_legacy_file_is_renamed_and_keeps_its_bytes() {
        let dir = folder("rename");
        std::fs::write(dir.join(LEGACY_CONFIG_FILE), TEXT).unwrap();
        let plan = plan(&dir, None, false).unwrap();
        assert_eq!(plan.steps.len(), 1);
        assert!(
            dir.join(LEGACY_CONFIG_FILE).is_file(),
            "a plan changes nothing"
        );
        apply(&plan).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join(CONFIG_FILE)).unwrap(),
            TEXT
        );
        assert!(!dir.join(LEGACY_CONFIG_FILE).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn keep_copies_and_leaves_the_legacy_file() {
        let dir = folder("keep");
        std::fs::write(dir.join(LEGACY_CONFIG_FILE), TEXT).unwrap();
        apply(&plan(&dir, None, true).unwrap()).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join(CONFIG_FILE)).unwrap(),
            TEXT
        );
        assert_eq!(
            std::fs::read_to_string(dir.join(LEGACY_CONFIG_FILE)).unwrap(),
            TEXT
        );
        let project = Project::find(&dir).unwrap();
        assert!(!project.is_legacy(), "ag.toml comes first");
        assert!(project.file_notice().unwrap().contains("is ignored"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_that_appears_before_the_rename_is_never_replaced() {
        let dir = folder("race");
        std::fs::write(dir.join(LEGACY_CONFIG_FILE), TEXT).unwrap();
        let plan = plan(&dir, None, false).unwrap();
        std::fs::write(dir.join(CONFIG_FILE), "[project]\nname = \"other\"\n").unwrap();
        assert!(apply(&plan).is_err());
        assert_eq!(
            std::fs::read_to_string(dir.join(LEGACY_CONFIG_FILE)).unwrap(),
            TEXT
        );
        assert!(
            std::fs::read_to_string(dir.join(CONFIG_FILE))
                .unwrap()
                .contains("other")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_project_on_ag_toml_needs_no_step() {
        let dir = folder("done");
        std::fs::write(dir.join(CONFIG_FILE), TEXT).unwrap();
        let plan = plan(&dir, None, false).unwrap();
        assert!(plan.steps.is_empty() && plan.notes.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_az_command_gets_an_ag_link_beside_it_once() {
        let dir = folder("link");
        let az = dir.join(LEGACY_NAME);
        std::fs::write(&az, "").unwrap();
        let first = plan(&dir, Some(&az), false).unwrap();
        assert_eq!(
            first.steps,
            vec![Step::LinkCommand {
                link: dir.join(NAME),
                target: LEGACY_NAME.to_string()
            }]
        );
        apply(&first).unwrap();
        assert_eq!(
            std::fs::read_link(dir.join(NAME)).unwrap(),
            PathBuf::from(LEGACY_NAME)
        );
        assert!(plan(&dir, Some(&az), false).unwrap().steps.is_empty());
        assert!(
            plan(&dir, Some(&dir.join(NAME)), false)
                .unwrap()
                .steps
                .is_empty()
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
