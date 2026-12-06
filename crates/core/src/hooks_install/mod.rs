mod agy;
mod events;
mod grok;

use crate::{Error, Result};
use std::path::{Path, PathBuf};

pub const GUARD_COMMAND: &str = "az guard # a3t-guard";
pub const GUARD_MARKER: &str = "# a3t-guard";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    Claude,
    Codex,
    Agy,
    Grok,
}

pub const AGENTS: [Agent; 4] = [Agent::Claude, Agent::Codex, Agent::Agy, Agent::Grok];

impl Agent {
    pub fn parse(name: &str) -> Result<Agent> {
        AGENTS
            .into_iter()
            .find(|a| a.name() == name)
            .ok_or_else(|| {
                Error::new(format!(
                    "unknown agent {name:?}: use claude, codex, agy, grok or --all"
                ))
            })
    }

    pub fn name(self) -> &'static str {
        match self {
            Agent::Claude => "claude",
            Agent::Codex => "codex",
            Agent::Agy => "agy",
            Agent::Grok => "grok",
        }
    }

    pub fn file(self, user_home: &Path) -> PathBuf {
        user_home.join(match self {
            Agent::Claude => ".claude/settings.json",
            Agent::Codex => ".codex/hooks.json",
            Agent::Agy => ".gemini/config/hooks.json",
            Agent::Grok => ".grok/config.toml",
        })
    }

    fn updated(self, text: &str) -> std::result::Result<String, String> {
        match self {
            Agent::Claude => events::updated(text, true),
            Agent::Codex => events::updated(text, false),
            Agent::Agy => agy::updated(text),
            Agent::Grok => grok::updated(text),
        }
    }
}

pub fn install(agent: Agent, user_home: &Path) -> Result<String> {
    let mut edits = Edits::default();
    let line = plan(&mut edits, agent, user_home)?;
    edits.write()?;
    Ok(line)
}

/// Puts the hook entries of one agent into `edits` and says what changes.
pub fn plan(edits: &mut Edits, agent: Agent, user_home: &Path) -> Result<String> {
    let file = agent.file(user_home);
    Ok(if edits.apply(&file, &|text| agent.updated(text))? {
        format!(
            "{}: installed the a3t hook entries in {}",
            agent.name(),
            file.display()
        )
    } else {
        format!(
            "{}: hook entries already present in {}",
            agent.name(),
            file.display()
        )
    })
}

/// The new text of each settings file, judged in full before the first
/// write. Each file has one name in a plan: a second name for it is refused,
/// because two agents that share a file would undo each other's entries.
#[derive(Default)]
pub struct Edits {
    files: Vec<Planned>,
}

struct Planned {
    name: PathBuf,
    real: PathBuf,
    first: String,
    last: String,
}

// The file behind `file`, with each link followed, also for a file that does
// not exist yet.
fn real_path(file: &Path) -> std::result::Result<PathBuf, String> {
    if std::fs::canonicalize(file).is_err()
        && std::fs::symlink_metadata(file).is_ok_and(|m| m.file_type().is_symlink())
    {
        return Err("the link points to a file that does not exist".into());
    }
    Ok(crate::secrets::guard::resolve_with_ancestor(file).unwrap_or_else(|| file.to_path_buf()))
}

impl Edits {
    /// Applies `update` to the text of `file` as this plan has it, and tells
    /// whether the text changed.
    pub(crate) fn apply(
        &mut self,
        file: &Path,
        update: &dyn Fn(&str) -> std::result::Result<String, String>,
    ) -> Result<bool> {
        let refuse =
            |why: String| Error::new(format!("{}: {why}. Nothing was written", file.display()));
        // A settings file can be a link into a dotfiles repo. The write goes
        // to the file behind it, so the link stays.
        let real = real_path(file).map_err(refuse)?;
        let index = match self.files.iter().position(|p| p.real == real) {
            Some(i) if self.files[i].name != file => {
                return Err(refuse(format!(
                    "it is one file with {}, and two agents cannot share it",
                    self.files[i].name.display()
                )));
            }
            Some(i) => i,
            None => {
                let text = match std::fs::read_to_string(&real) {
                    Ok(text) => text,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                    Err(e) => {
                        return Err(Error::new(format!("cannot read {}: {e}", file.display())));
                    }
                };
                self.files.push(Planned {
                    name: file.to_path_buf(),
                    real,
                    first: text.clone(),
                    last: text,
                });
                self.files.len() - 1
            }
        };
        let before = self.files[index].last.clone();
        let after = update(&before).map_err(refuse)?;
        if after == before {
            return Ok(false);
        }
        // A broken settings file stops every session of that agent, so the
        // new text must pass the same parser before it replaces the old file.
        if update(&after).as_deref() != Ok(after.as_str()) {
            return Err(refuse("the new file did not read back as written".into()));
        }
        self.files[index].last = after;
        Ok(true)
    }

    /// Tells whether this plan writes the file behind `path`.
    pub fn touches(&self, path: &Path) -> bool {
        real_path(path).is_ok_and(|real| self.files.iter().any(|p| p.real == real))
    }

    /// Writes each file whose text changed, one time.
    pub fn write(self) -> Result<()> {
        let changed: Vec<&Planned> = self.files.iter().filter(|p| p.first != p.last).collect();
        // An agent can save its settings while the plan runs. That save must
        // not be lost, so a file that is no longer as the plan read it stops
        // every write.
        for planned in &changed {
            let now = match std::fs::read_to_string(&planned.real) {
                Ok(text) => text,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(e) => {
                    return Err(Error::new(format!(
                        "cannot read {}: {e}",
                        planned.name.display()
                    )));
                }
            };
            if now != planned.first {
                return Err(Error::new(format!(
                    "{}: the file changed during the install, so nothing was written. Run the command again",
                    planned.name.display()
                )));
            }
        }
        for planned in changed {
            if let Some(parent) = planned.real.parent() {
                std::fs::create_dir_all(parent)?;
            }
            replace(&planned.real, &planned.last)?;
        }
        Ok(())
    }
}

// The new text goes to a file that this call creates, with the mode of the
// file it replaces: a settings file can hold tokens and be private.
fn replace(real: &Path, text: &str) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(real)
        .map(|m| m.permissions().mode() & 0o777)
        .unwrap_or(0o600);
    crate::fs_util::write_atomic(real, text.as_bytes(), Some(mode), false)
}

// What the installer would leave unchanged is what is installed. A marker
// somewhere else in the file does not count.
pub fn present(agent: Agent, user_home: &Path) -> Vec<&'static str> {
    let text = std::fs::read_to_string(agent.file(user_home)).unwrap_or_default();
    match agent {
        Agent::Claude => events::installed(&text, true),
        Agent::Codex => events::installed(&text, false),
        Agent::Agy | Agent::Grok => {
            if !text.is_empty() && agent.updated(&text).as_deref() == Ok(text.as_str()) {
                vec!["guard"]
            } else {
                Vec::new()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Edits;

    #[test]
    fn a_file_that_changes_after_the_plan_read_it_is_not_replaced() {
        let dir = std::env::temp_dir().join(format!("a3t-edits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.toml");
        std::fs::write(&file, "model = \"a\"\n").unwrap();

        let mut edits = Edits::default();
        let add = |t: &str| {
            Ok(if t.contains("x = 1") {
                t.to_string()
            } else {
                format!("{t}x = 1\n")
            })
        };
        assert!(edits.apply(&file, &add).unwrap());
        std::fs::write(&file, "model = \"b\"\n").unwrap();
        let error = edits.write().unwrap_err().to_string();
        assert!(error.contains("changed"), "{error}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "model = \"b\"\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
