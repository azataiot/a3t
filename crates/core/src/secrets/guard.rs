use super::{config_dir, run_dir_prefix};
use crate::Result;
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const MESSAGE: &str = "a3t guard: this call names an a3t key or a decrypted secret, so it is refused. Use `az secrets run -- <command>` to pass secrets to a command.";

fn home_tilde_needle(config: &Path, home: &Path) -> Option<String> {
    let rest = config.strip_prefix(home).ok()?;
    if rest.as_os_str().is_empty() {
        return Some("~".to_string());
    }
    Some(format!("~/{}", rest.display()))
}

// Fail closed and stay simple: refuse any hook input that names the key
// folder or a run folder, however the command around it is written.
pub fn check(input: &str) -> Result<bool> {
    let config = config_dir()?;
    let mut needles = vec![
        config.display().to_string(),
        ".config/a3t".to_string(),
        run_dir_prefix().to_string(),
    ];
    if let Some(home) = std::env::var_os("HOME")
        && let Some(tilde) = home_tilde_needle(&config, Path::new(&home))
    {
        needles.push(tilde);
    }
    let text = input.replace("\\/", "/");
    Ok(needles
        .iter()
        .any(|n| !n.is_empty() && text.contains(n.as_str())))
}

// The tools that write a file carry its new text. That text can name the key
// folder, as this source file does, so only the path of the file is judged.
const WRITERS: [&str; 6] = [
    "Edit",
    "Write",
    "MultiEdit",
    "NotebookEdit",
    "write_file",
    "edit_file",
];
const PATH_FIELDS: [&str; 4] = ["file_path", "notebook_path", "path", "Path"];
const WORD_BREAKS: &str = "'\"`;|&<>()=";

const MAX_SYMLINK_HOPS: usize = 40;

// Resolves a path by following links on the path itself or on its nearest
// existing ancestor, including dangling symlinks and `..` in the missing tail.
pub(crate) fn resolve_with_ancestor(path: &Path) -> Option<PathBuf> {
    let mut remaining = MAX_SYMLINK_HOPS;
    resolve_with_ancestor_budget(path, &mut remaining)
}

fn resolve_with_ancestor_budget(path: &Path, remaining: &mut usize) -> Option<PathBuf> {
    if let Ok(real) = std::fs::canonicalize(path) {
        return Some(real);
    }
    let mut tail = Vec::new();
    let mut cur = path;
    while let Some(comp) = cur.components().next_back() {
        tail.push(comp);
        cur = cur.parent()?;
        if let Ok(mut real) = std::fs::canonicalize(cur) {
            for part in tail.into_iter().rev() {
                match part {
                    std::path::Component::Normal(s) => {
                        real.push(s);
                        if let Ok(resolved) = std::fs::canonicalize(&real) {
                            real = resolved;
                        } else if let Ok(target) = std::fs::read_link(&real) {
                            if *remaining == 0 {
                                return None;
                            }
                            *remaining -= 1;
                            let next = if target.is_absolute() {
                                target
                            } else {
                                real.parent().map_or(target.clone(), |p| p.join(&target))
                            };
                            real = resolve_with_ancestor_budget(&next, remaining)?;
                        }
                    }
                    std::path::Component::ParentDir => {
                        real.pop();
                    }
                    std::path::Component::CurDir => {}
                    _ => return None,
                }
            }
            return Some(real);
        }
    }
    None
}

// True when the path, with every link in it followed, lies in the key folder
// or in a run folder.
fn resolves_to_secret(path: &str, cwd: &Path, config: &Path) -> bool {
    let path = if path == "~" {
        match std::env::var_os("HOME") {
            Some(home) => PathBuf::from(home),
            None => return false,
        }
    } else if let Some(rest) = path.strip_prefix("~/") {
        match std::env::var_os("HOME") {
            Some(home) => PathBuf::from(home).join(rest),
            None => return false,
        }
    } else {
        cwd.join(path)
    };
    let Some(real) = resolve_with_ancestor(&path) else {
        return false;
    };
    real.starts_with(config)
        || real.components().any(|c| {
            c.as_os_str()
                .to_string_lossy()
                .starts_with(run_dir_prefix())
        })
}

fn words(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::String(text) => out.extend(
            text.split(|c: char| c.is_whitespace() || WORD_BREAKS.contains(c))
                .filter(|w| !w.is_empty())
                .map(str::to_string),
        ),
        Value::Array(items) => items.iter().for_each(|v| words(v, out)),
        Value::Object(map) => map.values().for_each(|v| words(v, out)),
        _ => {}
    }
}

fn names_secret(input: &str, event: Option<&Value>, cwd: &Path) -> Result<bool> {
    let config = config_dir()?;
    let config = resolve_with_ancestor(&config).unwrap_or(config);
    let tool = event
        .and_then(|e| {
            e.get("tool_name")
                .or_else(|| e.get("toolCall")?.get("name"))
        })
        .and_then(Value::as_str);
    let tool_input = event.and_then(|e| {
        e.get("tool_input")
            .or_else(|| e.get("toolCall")?.get("args"))
    });
    if let (Some(tool), Some(tool_input)) = (tool, tool_input)
        && WRITERS.contains(&tool)
    {
        let mut saw_path = false;
        for field in PATH_FIELDS {
            if let Some(path) = tool_input.get(field).and_then(Value::as_str) {
                saw_path = true;
                if check(path)? || resolves_to_secret(path, cwd, &config) {
                    return Ok(true);
                }
            }
        }
        if saw_path {
            return Ok(false);
        }
    }
    if check(input)? {
        return Ok(true);
    }
    let mut candidates = Vec::new();
    if let Some(event) = event {
        words(event, &mut candidates);
    }
    Ok(candidates
        .iter()
        .any(|word| resolves_to_secret(word, cwd, &config)))
}

pub fn deny_as_json() -> String {
    serde_json::json!({"decision": "deny", "reason": MESSAGE}).to_string()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Refuse,
    // agy reads the decision from stdout and ignores the exit code.
    RefuseAsJson,
}

// Keys in ~/.config/a3t open every project's vault, so the guard protects
// them in every folder, not only inside a3t repos.
pub fn decide(input: &str, process_cwd: &Path) -> Result<Verdict> {
    let event: Option<Value> = serde_json::from_str(input).ok();
    let session_cwd = event
        .as_ref()
        .and_then(|e| e.get("cwd")?.as_str())
        .map(PathBuf::from);
    let cwd = session_cwd.as_deref().unwrap_or(process_cwd);
    if !names_secret(input, event.as_ref(), cwd)? {
        return Ok(Verdict::Pass);
    }
    let agy = event.is_some_and(|e| e.get("toolCall").is_some());
    Ok(if agy {
        Verdict::RefuseAsJson
    } else {
        Verdict::Refuse
    })
}

#[cfg(test)]
mod tests {
    use super::{home_tilde_needle, resolve_with_ancestor, resolves_to_secret};
    use std::path::Path;

    #[test]
    fn home_tilde_needle_uses_path_boundaries() {
        assert_eq!(
            home_tilde_needle(Path::new("/Users/sam/.config/a3t"), Path::new("/Users/sam")),
            Some("~/.config/a3t".to_string())
        );
        assert_eq!(
            home_tilde_needle(Path::new("/Users/sam/keys"), Path::new("/Users/sam/")),
            Some("~/keys".to_string())
        );
        assert_eq!(
            home_tilde_needle(Path::new("/Users/sam"), Path::new("/Users/sam")),
            Some("~".to_string())
        );
        assert_eq!(
            home_tilde_needle(Path::new("/Users/sam/keys"), Path::new("/Users/sa")),
            None
        );
    }

    #[test]
    fn resolves_to_secret_expands_bare_tilde() {
        let Some(home) = std::env::var_os("HOME") else {
            return;
        };
        let home_real =
            std::fs::canonicalize(&home).unwrap_or_else(|_| std::path::PathBuf::from(&home));
        assert!(resolves_to_secret("~", Path::new("/"), &home_real));
        assert!(!resolves_to_secret(
            "~",
            Path::new("/"),
            &home_real.join(".config/a3t-unlikely-subdir")
        ));
    }

    #[test]
    fn resolve_with_ancestor_bounds_total_hops_across_symlink_dag() {
        let root =
            std::env::temp_dir().join(format!("a3t-guard-dag-{}", crate::fs_util::unique_tag()));
        std::fs::create_dir_all(&root).unwrap();

        let l0 = root.join("l0");
        std::os::unix::fs::symlink(root.join("missing"), &l0).unwrap();
        for i in 1..=16 {
            let prev = format!("l{}", i - 1);
            let link = root.join(format!("l{i}"));
            std::os::unix::fs::symlink(format!("{prev}/../{prev}"), &link).unwrap();
        }
        assert!(resolve_with_ancestor(&root.join("l16")).is_none());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn resolve_with_ancestor_follows_dangling_symlinks_and_stops_on_cycles() {
        let root =
            std::env::temp_dir().join(format!("a3t-guard-test-{}", crate::fs_util::unique_tag()));
        let config = root.join("config");
        std::fs::create_dir_all(&config).unwrap();
        let config_real = std::fs::canonicalize(&config).unwrap();

        let dangling = root.join("sneaky-link");
        std::os::unix::fs::symlink(config.join("future-key"), &dangling).unwrap();
        assert!(
            resolves_to_secret(&dangling.display().to_string(), &root, &config_real),
            "dangling symlink into config dir must be caught"
        );

        let dir_link = root.join("sneaky-dir");
        std::os::unix::fs::symlink(config.join("missing-sub"), &dir_link).unwrap();
        assert!(
            resolves_to_secret(
                &dir_link.join("identity").display().to_string(),
                &root,
                &config_real
            ),
            "path through dangling symlink into config dir must be caught"
        );

        let a = root.join("loop-a");
        let b = root.join("loop-b");
        std::os::unix::fs::symlink(&b, &a).unwrap();
        std::os::unix::fs::symlink(&a, &b).unwrap();
        assert!(resolve_with_ancestor(&a).is_none());

        let _ = std::fs::remove_dir_all(&root);
    }
}
