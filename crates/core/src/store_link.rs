use crate::init::{LINK_NAME, ignore_link};
use crate::{Error, Home, Project, Result, git};
use std::path::PathBuf;

// One file of a project in the store that a3t links into the root of the repo.
pub struct StoreLink {
    pub store_name: &'static str,
    pub link_name: &'static str,
    // Subject and verb of the refusals, as in "the rules" and "are".
    pub subject: &'static str,
    pub verb: &'static str,
}

pub enum State {
    // The store holds no such file for the project.
    Absent,
    Linked,
    Missing,
    // The repo has its own file or link of that name. The text says which.
    Blocked(String),
}

impl StoreLink {
    pub fn store_file(&self, home: &Home, project: &str) -> PathBuf {
        home.project(project).join(self.store_name)
    }

    // The link goes through ./a3t, so it stays valid when the store moves.
    pub fn target(&self) -> PathBuf {
        PathBuf::from(LINK_NAME).join(self.store_name)
    }

    pub fn state(&self, home: &Home, project: &Project) -> Result<State> {
        let Self {
            link_name,
            subject,
            verb,
            ..
        } = self;
        let source = self.store_file(home, &project.name);
        match std::fs::symlink_metadata(&source) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => {
                return Err(Error::new(format!(
                    "{} is not a plain file, so {subject} {verb} not linked",
                    source.display()
                )));
            }
            Err(_) => return Ok(State::Absent),
        }
        let link = project.root.join(link_name);
        if git::succeeds(
            &project.root,
            &["ls-files", "--error-unmatch", "--", link_name],
        ) {
            return Ok(State::Blocked(format!(
                "git tracks {link_name} in {}, so {subject} in the store {verb} not linked. Remove it from git first",
                project.root.display()
            )));
        }
        Ok(match std::fs::read_link(&link) {
            Ok(existing) if existing == self.target() => State::Linked,
            Ok(existing) => State::Blocked(format!(
                "{} links to {}, so {subject} in the store {verb} not linked. Remove the link first",
                link.display(),
                existing.display()
            )),
            Err(_) if std::fs::symlink_metadata(&link).is_ok() => State::Blocked(format!(
                "{} is a real file, so {subject} in the store {verb} not linked. Move it away first",
                link.display()
            )),
            Err(_) => State::Missing,
        })
    }

    // Links the file from the store into the repo. A repo with its own file
    // keeps it: a3t never replaces a file it did not make.
    // False when the store holds no such file for the project.
    pub fn link(&self, home: &Home, project: &Project) -> Result<bool> {
        match self.state(home, project)? {
            State::Absent => return Ok(false),
            State::Blocked(why) => return Err(Error::new(why)),
            State::Linked => {}
            State::Missing => {
                std::os::unix::fs::symlink(self.target(), project.root.join(self.link_name))?;
            }
        }
        ignore_link(&project.root, self.link_name)?;
        Ok(true)
    }
}
