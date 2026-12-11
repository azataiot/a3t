// Git worktrees: list, add, copy, inspect and remove them. This came from
// w3 (at its commit fda0e6e), the former worktree tool, which `ag worktree` replaces.
mod git;
mod name;
mod porcelain;
pub mod slim;
mod status;

pub use git::{
    Apply, Branch, Changes, add, apply, branches, changes, delete_branch, included_files, list,
    remove, remove_checked, remove_clean, status, untracked_files,
};
pub use name::validate_name;
pub use porcelain::{Worktree, parse_porcelain};
pub use status::Status;

use std::fmt;
use std::path::PathBuf;

#[derive(Debug)]
pub enum Error {
    UnsafeRemoval { reason: &'static str, path: PathBuf },
    InvalidName(String),
    Spawn(std::io::Error),
    Git(String),
    Parse(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::UnsafeRemoval { reason, path } => {
                write!(f, "refusing to remove {}: {reason}", path.display())
            }
            Error::InvalidName(message) | Error::Git(message) => f.write_str(message),
            Error::Spawn(error) => write!(f, "failed to run git: {error}"),
            Error::Parse(line) => write!(f, "unexpected porcelain line: {line}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Spawn(error) => Some(error),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Error::Spawn(error)
    }
}
