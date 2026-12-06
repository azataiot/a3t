use crate::hooks_install::Agent;
use crate::store_link::StoreLink;
use crate::{Error, Home, Project, Result};
use std::path::{Path, PathBuf};

pub const FILE: &str = "AGENTS.md";

const LINK: StoreLink = StoreLink {
    store_name: FILE,
    link_name: FILE,
    subject: "the rules",
    verb: "are",
};

pub fn store_file(home: &Home, project: &str) -> PathBuf {
    LINK.store_file(home, project)
}

pub fn target() -> PathBuf {
    LINK.target()
}

// Links the project's rules from the store into the repo. A repo with its
// own rules file keeps it.
// False when the store holds no rules for the project.
pub fn link(home: &Home, project: &Project) -> Result<bool> {
    LINK.link(home, project)
}

const BACKUP_SUFFIX: &str = ".before-a3t";
// agy cuts a global rules file at this size.
pub const SMALLEST_AGENT_LIMIT: u64 = 24_000;

// One rules file for every agent and every project, in the user scope.
pub fn global_source(home: &Home) -> PathBuf {
    home.root.join("user").join(FILE)
}

// Claude reads no AGENTS.md at the user level, so its link keeps its own name.
pub fn global_target(agent: Agent, user_home: &Path) -> PathBuf {
    match agent {
        Agent::Claude => return crate::home::claude_home(user_home).join("CLAUDE.md"),
        Agent::Codex => return crate::home::codex_home(user_home).join("AGENTS.md"),
        Agent::Agy | Agent::Grok => {}
    }
    user_home.join(match agent {
        Agent::Claude | Agent::Codex => unreachable!("handled above"),
        Agent::Agy => ".gemini/AGENTS.md",
        Agent::Grok => ".grok/AGENTS.md",
    })
}

pub fn global_linked(home: &Home, agent: Agent, user_home: &Path) -> bool {
    std::fs::read_link(global_target(agent, user_home)).is_ok_and(|t| t == global_source(home))
}

enum GlobalStep {
    Linked,
    Skipped(PathBuf),
    Link(Option<PathBuf>),
}

// What linking the global rules for one agent does, with every refusal known
// before anything moves.
fn global_step(home: &Home, agent: Agent, user_home: &Path) -> Result<GlobalStep> {
    let source = global_source(home);
    if !std::fs::symlink_metadata(&source).is_ok_and(|m| m.is_file()) {
        return Err(Error::new(format!(
            "the store holds no user/{FILE} at {}, so no rules are linked",
            source.display()
        )));
    }
    let link = global_target(agent, user_home);
    let real = |p: &Path| std::fs::canonicalize(p).ok();
    if link.file_name() == source.file_name()
        && link.parent().and_then(real).is_some()
        && link.parent().and_then(real) == source.parent().and_then(real)
    {
        return Err(Error::new(format!(
            "{} is the rules file itself, so no link is made",
            link.display()
        )));
    }
    if global_linked(home, agent, user_home) {
        return Ok(GlobalStep::Linked);
    }
    let folder = link.parent().unwrap_or(user_home);
    if !folder.is_dir() {
        return Ok(GlobalStep::Skipped(folder.to_path_buf()));
    }
    if std::fs::symlink_metadata(&link).is_err() {
        return Ok(GlobalStep::Link(None));
    }
    let mut backup = link.clone().into_os_string();
    backup.push(BACKUP_SUFFIX);
    let backup = PathBuf::from(backup);
    if std::fs::symlink_metadata(&backup).is_ok() {
        return Err(Error::new(format!(
            "{} is in the way and {} already exists. Move one of them away first",
            link.display(),
            backup.display()
        )));
    }
    Ok(GlobalStep::Link(Some(backup)))
}

/// Refuses, with no change, a global rules link that cannot be made.
pub fn check_global(home: &Home, agent: Agent, user_home: &Path) -> Result<()> {
    global_step(home, agent, user_home).map(|_| ())
}

// Links the global rules to the place one agent reads. A file or a link that
// is in the way moves to a backup beside it, and an older backup is never
// replaced. An agent with no config folder is not installed, so it is skipped.
pub fn install_global(home: &Home, agent: Agent, user_home: &Path) -> Result<String> {
    let name = agent.name();
    let source = global_source(home);
    let link = global_target(agent, user_home);
    let backup = match global_step(home, agent, user_home)? {
        GlobalStep::Linked => return Ok(format!("{name} rules: already linked")),
        GlobalStep::Skipped(folder) => {
            return Ok(format!(
                "{name} rules: skipped, {} does not exist",
                folder.display()
            ));
        }
        GlobalStep::Link(backup) => backup,
    };
    let mut kept = String::new();
    if let Some(backup) = backup {
        std::fs::rename(&link, &backup)?;
        kept = format!(", the old file is {}", backup.display());
    }
    std::os::unix::fs::symlink(&source, &link)?;
    Ok(format!(
        "{name} rules: {} -> {}{kept}",
        link.display(),
        source.display()
    ))
}
