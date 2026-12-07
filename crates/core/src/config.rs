mod diagnostics;
mod validation;

pub use validation::{SCHEMA, check};

use crate::{Error, Project, Result};
use toml::Value;

pub const WORKFLOW_KEYS: [&str; 10] = [
    "branch",
    "base",
    "merge",
    "release",
    "review",
    "worktree",
    "test",
    "lint",
    "check",
    "excalidraw",
];

// The skills read these defaults, so a change here changes what they do.
pub fn get(project: &Project, key: &str) -> Result<String> {
    let raw = project.workflow(key);
    let scalar = || raw.map(scalar_text).unwrap_or_default();
    let or = |default: &str| {
        let value = scalar();
        if value.is_empty() {
            default.to_string()
        } else {
            value
        }
    };
    match key {
        "branch" => Ok(or("direct")),
        "base" => Ok(or("main")),
        "merge" => Ok(or("squash")),
        "release" => Ok(or("none")),
        "worktree" => Ok(or("false")),
        "review" => Ok(raw.map(list_text).unwrap_or_default()),
        "test" | "lint" | "check" => Ok(scalar()),
        "excalidraw" => Ok(or(&project.name)),
        _ => Err(Error::new(format!("unknown key: {key}"))),
    }
}

fn scalar_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn list_text(value: &Value) -> String {
    match value {
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(","),
        Value::String(s) => s.clone(),
        _ => String::new(),
    }
}
