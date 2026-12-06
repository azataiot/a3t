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
/// write. Two names for one file share one entry, so each change sees the
/// change before it.
#[derive(Default)]
pub struct Edits {
    files: Vec<(PathBuf, String, String)>,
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
        let real = match std::fs::canonicalize(file) {
            Ok(real) => real,
            Err(_) if std::fs::symlink_metadata(file).is_ok_and(|m| m.file_type().is_symlink()) => {
                return Err(refuse(
                    "the link points to a file that does not exist".into(),
                ));
            }
            Err(_) => file.to_path_buf(),
        };
        let index = match self.files.iter().position(|(r, _, _)| *r == real) {
            Some(i) => i,
            None => {
                let text = match std::fs::read_to_string(&real) {
                    Ok(text) => text,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                    Err(e) => {
                        return Err(Error::new(format!("cannot read {}: {e}", file.display())));
                    }
                };
                self.files.push((real, text.clone(), text));
                self.files.len() - 1
            }
        };
        let before = self.files[index].2.clone();
        let after = update(&before).map_err(refuse)?;
        if after == before {
            return Ok(false);
        }
        // A broken settings file stops every session of that agent, so the
        // new text must pass the same parser before it replaces the old file.
        if update(&after).as_deref() != Ok(after.as_str()) {
            return Err(refuse("the new file did not read back as written".into()));
        }
        self.files[index].2 = after;
        Ok(true)
    }

    /// Writes each file whose text changed, one time.
    pub fn write(self) -> Result<()> {
        for (real, first, last) in self.files {
            if first == last {
                continue;
            }
            if let Some(parent) = real.parent() {
                std::fs::create_dir_all(parent)?;
            }
            replace(&real, &last)?;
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
