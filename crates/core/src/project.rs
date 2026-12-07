use crate::docs::check_part;
use crate::{Error, Result};
use std::path::{Path, PathBuf};
use toml::Table;

// Whether a3t owns a repo's session hooks. a3t knows only its own name: a
// repo with no key, or with the name of another tool, is not a3t's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Store {
    A3t,
    Other(Option<String>),
}

#[derive(Debug)]
pub struct Project {
    pub name: String,
    pub root: PathBuf,
    pub table: Table,
}

impl Project {
    pub fn find(start: &Path) -> Result<Project> {
        Project::find_optional(start)?.ok_or_else(|| {
            Error::new(format!(
                "no az.toml in {} or any parent folder",
                start.display()
            ))
        })
    }

    pub fn find_optional(start: &Path) -> Result<Option<Project>> {
        Self::find_file(start)
            .map(|path| Self::load(&path))
            .transpose()
    }

    pub(crate) fn find_file(start: &Path) -> Option<PathBuf> {
        start
            .ancestors()
            .map(|dir| dir.join("az.toml"))
            .find(|candidate| candidate.is_file())
    }

    pub fn store(&self) -> Result<Store> {
        match self.table.get("project").and_then(|p| p.get("store")) {
            None => Ok(Store::Other(None)),
            Some(value) => match value.as_str() {
                Some("a3t") => Ok(Store::A3t),
                Some(other) => Ok(Store::Other(Some(other.to_string()))),
                None => Err(Error::new(format!(
                    "{}: [project] store must be text, such as \"a3t\"",
                    self.root.join("az.toml").display()
                ))),
            },
        }
    }

    pub fn load(toml_path: &Path) -> Result<Project> {
        let text = std::fs::read_to_string(toml_path)?;
        let table: Table = text
            .parse()
            .map_err(|e| Error::new(format!("{} is not valid TOML: {e}", toml_path.display())))?;
        let name = table
            .get("project")
            .and_then(|p| p.get("name"))
            .and_then(|n| n.as_str())
            .filter(|n| !n.is_empty())
            .ok_or_else(|| Error::new(format!("{} has no [project] name", toml_path.display())))?
            .to_string();
        if check_part(&name).is_err() {
            return Err(Error::new(format!(
                "{}: project name {name:?} must be one plain folder name: \
                 letters, digits, '.', '_' and '-', not starting with '.'",
                toml_path.display()
            )));
        }
        let root = toml_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        Ok(Project { name, root, table })
    }

    pub fn workflow(&self, key: &str) -> Option<&toml::Value> {
        self.table.get("workflow").and_then(|w| w.get(key))
    }
}
