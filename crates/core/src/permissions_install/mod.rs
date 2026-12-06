mod claude;
mod codex;

use crate::hooks_install::{AGENTS, Agent, check as check_file, rewrite};
use crate::{Home, Result};
use std::path::{Path, PathBuf};

// Where the store and the vault are, in the two forms an agent reads.
pub(crate) struct Places {
    store: PathBuf,
    vault: PathBuf,
    user_home: PathBuf,
}

impl Places {
    fn new(home: &Home, user_home: &Path) -> Places {
        Places {
            store: home.root.clone(),
            vault: home.vault(),
            user_home: user_home.to_path_buf(),
        }
    }

    // Claude reads `~/x` from the home folder and `//x` from the root. A
    // single slash is relative to the settings file. A pattern character in
    // the path would let the rule reach other folders.
    fn rule_path(&self, path: &Path) -> std::result::Result<String, String> {
        let text = path.display().to_string();
        if text.contains(['*', '?', '[', ']', '{', '}', '\\']) {
            return Err(format!(
                "{text} holds a pattern character, so a Claude rule for it is not exact"
            ));
        }
        Ok(match path.strip_prefix(&self.user_home) {
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => format!("/{text}"),
        })
    }

    fn dir_path(&self, path: &Path) -> String {
        match path.strip_prefix(&self.user_home) {
            Ok(rest) => format!("~/{}", rest.display()),
            Err(_) => path.display().to_string(),
        }
    }
}

fn files(agent: Agent, user_home: &Path) -> Vec<PathBuf> {
    match agent {
        Agent::Claude => vec![agent.file(user_home)],
        Agent::Codex => vec![
            user_home.join(".codex/config.toml"),
            user_home.join(".codex/rules/default.rules"),
        ],
        Agent::Agy | Agent::Grok => Vec::new(),
    }
}

/// Refuses, with no write, a file that the permission rules cannot go into.
pub fn check(home: &Home, agent: Agent, user_home: &Path) -> Result<()> {
    let places = Places::new(home, user_home);
    let files = files(agent, user_home);
    match agent {
        Agent::Claude => check_file(&files[0], &|text| claude::updated(text, &places)),
        Agent::Codex => {
            let root = places.store.display().to_string();
            check_file(&files[0], &|text| codex::config_updated(text, &root))?;
            check_file(&files[1], &|text| Ok(codex::rules_updated(text)))
        }
        Agent::Agy | Agent::Grok => Ok(()),
    }
}

/// Writes the permission rules that let an agent use the store and `az`
/// with no prompt.
pub fn install(home: &Home, agent: Agent, user_home: &Path) -> Result<String> {
    let places = Places::new(home, user_home);
    let files = files(agent, user_home);
    let mut changed = false;
    match agent {
        Agent::Claude => {
            changed |= rewrite(&files[0], &|text| claude::updated(text, &places))?;
        }
        Agent::Codex => {
            let root = places.store.display().to_string();
            changed |= rewrite(&files[0], &|text| codex::config_updated(text, &root))?;
            changed |= rewrite(&files[1], &|text| Ok(codex::rules_updated(text)))?;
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
                Agent::Codex => codex::present(
                    &read(&files[0]),
                    &read(&files[1]),
                    &places.store.display().to_string(),
                ),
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
