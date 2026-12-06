mod claude;
mod codex;

use crate::hooks_install::{AGENTS, Agent, Edits};
use crate::{Error, Home, Result};
use std::path::{Path, PathBuf};

// Where the store and the vault are, in the forms an agent reads.
pub(crate) struct Places {
    store: PathBuf,
    vault: PathBuf,
    user_home: PathBuf,
}

// The names a3t installs under, and the secrets verbs that change what the
// vault holds or which version is in use. These prompt in every agent.
// `az secrets run` stays allowed on purpose: the owner chose no prompt for
// it, so an agent can run any program with the secrets.
pub(crate) const BINS: [&str; 2] = ["az", "a3t"];
pub(crate) const SECRET_CHANGES: [&str; 5] = ["set", "delete", "rotate", "import", "use"];

const PATTERN: [char; 7] = ['*', '?', '[', ']', '{', '}', '\\'];

impl Places {
    fn new(home: &Home, user_home: &Path) -> Places {
        Places {
            store: home.root.clone(),
            vault: home.vault(),
            user_home: user_home.to_path_buf(),
        }
    }

    // Claude reads `~/x` from the home folder and `//x` from the root. A
    // single slash is relative to the settings file. Only the part after the
    // anchor is a pattern, and a pattern character there would let the rule
    // reach other folders.
    fn rule_path(&self, path: &Path) -> std::result::Result<String, String> {
        exact(path)?;
        let (anchor, rest) = match path.strip_prefix(&self.user_home) {
            Ok(rest) => ("~/", rest),
            Err(_) => ("/", path),
        };
        let rest = exact(rest)?;
        if rest.contains(PATTERN) {
            return Err(format!(
                "{} holds a pattern character, so a Claude rule for it is not exact",
                path.display()
            ));
        }
        Ok(format!("{anchor}{rest}"))
    }

    fn dir_path(&self, path: &Path) -> std::result::Result<String, String> {
        exact(path)?;
        Ok(match path.strip_prefix(&self.user_home) {
            Ok(rest) => format!("~/{}", exact(rest)?),
            Err(_) => exact(path)?.to_string(),
        })
    }

    fn store_text(&self) -> std::result::Result<&str, String> {
        exact(&self.store)
    }
}

// A path that is not UTF-8 shows as lossy text, which can name another
// folder, so it gets no rule.
fn exact(path: &Path) -> std::result::Result<&str, String> {
    path.to_str()
        .ok_or(format!("{} is not UTF-8 text", path.display()))
}

fn files(agent: Agent, user_home: &Path) -> Vec<PathBuf> {
    match agent {
        Agent::Claude => vec![agent.file(user_home)],
        Agent::Codex => vec![
            user_home.join(".codex/config.toml"),
            user_home.join(".codex/rules/a3t.rules"),
        ],
        Agent::Agy | Agent::Grok => Vec::new(),
    }
}

/// Puts the permission rules that let an agent use the store and `az` with
/// no prompt into `edits`, and says what changes.
pub fn plan(edits: &mut Edits, home: &Home, agent: Agent, user_home: &Path) -> Result<String> {
    let places = Places::new(home, user_home);
    let files = files(agent, user_home);
    let mut changed = false;
    match agent {
        Agent::Claude => {
            changed |= edits.apply(&files[0], &|text| claude::updated(text, &places))?;
        }
        Agent::Codex => {
            let root = places.store_text().map_err(Error::new)?;
            changed |= edits.apply(&files[0], &|text| codex::config_updated(text, root))?;
            changed |= edits.apply(&files[1], &codex::rules_updated)?;
        }
        Agent::Agy | Agent::Grok => {
            return Ok(format!(
                "{}: no permission rules for this agent yet",
                agent.name()
            ));
        }
    }
    let names: Vec<String> = files.iter().map(|f| f.display().to_string()).collect();
    Ok(if changed {
        format!(
            "{}: installed the permission rules in {}",
            agent.name(),
            names.join(", ")
        )
    } else {
        format!("{}: permission rules already present", agent.name())
    })
}

/// One `az doctor` line for each agent that has permission rules.
pub fn doctor_lines(home: &Home, user_home: &Path) -> Vec<String> {
    let places = Places::new(home, user_home);
    let read = |path: &Path| std::fs::read_to_string(path).unwrap_or_default();
    AGENTS
        .into_iter()
        .filter_map(|agent| {
            let files = files(agent, user_home);
            let groups: Vec<(&str, bool)> = match agent {
                Agent::Claude => claude::present(&read(&files[0]), &places),
                Agent::Codex => {
                    codex::present(&read(&files[0]), &read(&files[1]), places.store_text().ok())
                }
                Agent::Agy | Agent::Grok => return None,
            };
            let missing: Vec<&str> = groups.iter().filter(|g| !g.1).map(|g| g.0).collect();
            let name = agent.name();
            Some(if missing.is_empty() {
                let all: Vec<&str> = groups.iter().map(|g| g.0).collect();
                format!("{name} permissions: {}", all.join(", "))
            } else {
                format!(
                    "{name} permissions: missing {}, run `az hooks install {name} --permissions`",
                    missing.join(", ")
                )
            })
        })
        .collect()
}
