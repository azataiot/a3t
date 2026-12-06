use crate::store_link::{State, StoreLink};
use crate::{Home, Project, Result};
use std::path::Path;

pub const LINK: StoreLink = StoreLink {
    store_name: "worktreeinclude",
    link_name: ".worktreeinclude",
    subject: "the worktree include file",
    verb: "is",
};

pub fn link(home: &Home, project: &Project) -> Result<bool> {
    LINK.link(home, project)
}

// A project with no such file in the store does not use the feature, so it
// gets no line.
pub fn doctor_line(home: &Home, cwd: &Path) -> Option<String> {
    let project = Project::find(cwd).ok()?;
    let (stored, name) = (LINK.store_name, LINK.link_name);
    let state = match LINK.state(home, &project) {
        Ok(State::Absent) => return None,
        Ok(State::Linked) => format!("./{name} links to the store"),
        Ok(State::Missing) => {
            format!("the store holds {stored}, but ./{name} is missing. Run `az init`")
        }
        Ok(State::Blocked(_)) => {
            format!("./{name} is blocked by another file, so the store file is not linked")
        }
        Err(e) => e.to_string(),
    };
    Some(format!("worktree include: {state}"))
}
