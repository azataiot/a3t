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
    let file = agent.file(user_home);
    if rewrite(&file, &|text| agent.updated(text))? {
        Ok(format!(
            "{}: installed the a3t hook entries in {}",
            agent.name(),
            file.display()
        ))
    } else {
        Ok(format!(
            "{}: hook entries already present in {}",
            agent.name(),
            file.display()
        ))
    }
}

/// Applies `update` to an agent settings file and tells whether it changed.
pub(crate) fn rewrite(
    file: &Path,
    update: &dyn Fn(&str) -> std::result::Result<String, String>,
) -> Result<bool> {
    let Some((real, after)) = planned(file, update)? else {
        return Ok(false);
    };
    if let Some(parent) = real.parent() {
        std::fs::create_dir_all(parent)?;
    }
    replace(&real, &after)?;
    Ok(true)
}

/// Runs `update` without a write, so a refusal shows before any file changes.
pub(crate) fn check(
    file: &Path,
    update: &dyn Fn(&str) -> std::result::Result<String, String>,
) -> Result<()> {
    planned(file, update).map(|_| ())
}

/// The hook entries refuse a file they cannot read, without a write.
pub fn check_install(agent: Agent, user_home: &Path) -> Result<()> {
    check(&agent.file(user_home), &|text| agent.updated(text))
}

// The file to write and its new text, or None when nothing changes.
fn planned(
    file: &Path,
    update: &dyn Fn(&str) -> std::result::Result<String, String>,
) -> Result<Option<(PathBuf, String)>> {
    let refuse =
        |why: String| Error::new(format!("{}: {why}. Nothing was written", file.display()));
    // A settings file can be a link into a dotfiles repo. The write goes to
    // the file behind it, so the link stays.
    let real = match std::fs::canonicalize(file) {
        Ok(real) => real,
        Err(_) if std::fs::symlink_metadata(file).is_ok_and(|m| m.file_type().is_symlink()) => {
            return Err(refuse(
                "the link points to a file that does not exist".into(),
            ));
        }
        Err(_) => file.to_path_buf(),
    };
    let before = match std::fs::read_to_string(&real) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(Error::new(format!("cannot read {}: {e}", file.display()))),
    };
    let after = update(&before).map_err(refuse)?;
    if after == before {
        return Ok(None);
    }
    // A broken settings file stops every session of that agent, so the new
    // text must pass the same parser before it replaces the old file.
    if update(&after).as_deref() != Ok(after.as_str()) {
        return Err(refuse("the new file did not read back as written".into()));
    }
    Ok(Some((real, after)))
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
