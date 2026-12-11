use super::{BINS, Places, SECRET_CHANGES, SECRET_CHANGES_NO_ARGS};
use serde_json::{Map, Value};

// Each entry goes into one list of `permissions`. The group names the entry
// in `ag doctor`.
type Entries = Vec<(&'static str, &'static str, String)>;

fn entries(places: &Places) -> Result<Entries, String> {
    let store = places.rule_path(&places.store)?;
    let mut out = vec![
        ("store", "allow", format!("Read({store}/**)")),
        ("store", "allow", format!("Edit({store}/**)")),
        (
            "store",
            "additionalDirectories",
            places.dir_path(&places.store)?,
        ),
    ];
    for bin in BINS {
        out.push(("az", "allow", format!("Bash({bin} *)")));
    }
    // Claude checks ask before allow, so these prompt in spite of `ag *`.
    // Zero-argument verbs need an exact entry too because ` *` requires an argument.
    for bin in BINS {
        for verb in SECRET_CHANGES {
            if SECRET_CHANGES_NO_ARGS.contains(&verb) {
                out.push(("secrets", "ask", format!("Bash({bin} secrets {verb})")));
            }
            out.push(("secrets", "ask", format!("Bash({bin} secrets {verb} *)")));
        }
    }
    let vault = places.rule_path(&places.vault)?;
    out.push(("secrets", "deny", format!("Edit({vault}/**)")));
    Ok(out)
}

fn parsed(text: &str) -> Result<Value, String> {
    if text.trim().is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    serde_json::from_str(text).map_err(|e| format!("not valid JSON ({e})"))
}

pub fn updated(text: &str, places: &Places) -> Result<String, String> {
    if crate::hooks_install::claude_off(text) {
        return Err("disableAllHooks turns the hooks off, so the guard would not run".into());
    }
    let entries = entries(places)?;
    let mut root = parsed(text)?;
    let before = root.clone();
    let permissions = root
        .as_object_mut()
        .ok_or("the top-level JSON value is not an object")?
        .entry("permissions")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or("\"permissions\" is not an object")?;
    for (_, key, entry) in entries {
        let list = permissions
            .entry(key)
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .ok_or(format!("permissions.{key} is not a list"))?;
        let wanted = Value::String(entry);
        if !list.contains(&wanted) {
            list.push(wanted);
        }
    }
    if root == before {
        return Ok(text.to_string());
    }
    let mut out = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    out.push('\n');
    Ok(out)
}

pub fn present(text: &str, places: &Places) -> Vec<(&'static str, bool)> {
    let root = parsed(text).unwrap_or(Value::Null);
    let has = |key: &str, entry: &str| {
        root.get("permissions")
            .and_then(|p| p.get(key)?.as_array())
            .is_some_and(|list| list.iter().any(|v| v.as_str() == Some(entry)))
    };
    let Ok(entries) = entries(places) else {
        return vec![("store", false), ("az", false), ("secrets", false)];
    };
    let mut groups: Vec<(&'static str, bool)> = Vec::new();
    for (group, key, entry) in &entries {
        let found = has(key, entry);
        match groups.iter_mut().find(|g| g.0 == *group) {
            Some(g) => g.1 &= found,
            None => groups.push((group, found)),
        }
    }
    groups
}
