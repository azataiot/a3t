use toml::{Table, Value};

const TABLE: &str = "sandbox_workspace_write";
const KEY: &str = "writable_roots";
const MARKER: &str = "# a3t-permissions";

// `allow` runs the command outside the sandbox, so `az sync` can write the
// store's `.git` and reach its remote. The most restrictive match wins, so
// the secret changes still prompt.
fn rules() -> Vec<String> {
    let mut out = Vec::new();
    for bin in ["az", "a3t"] {
        out.push(format!(
            "prefix_rule(pattern = [\"{bin}\"], decision = \"allow\")  {MARKER}"
        ));
    }
    for bin in ["az", "a3t"] {
        out.push(format!(
            "prefix_rule(pattern = [\"{bin}\", \"secrets\", [\"set\", \"delete\", \"rotate\"]], decision = \"prompt\")  {MARKER}"
        ));
    }
    out
}

fn owned(line: &str) -> bool {
    line.trim_end().ends_with(MARKER)
}

pub fn rules_updated(text: &str) -> String {
    let wanted = rules();
    let mut lines: Vec<&str> = text
        .lines()
        .filter(|l| !owned(l) || wanted.iter().any(|w| w == l))
        .collect();
    for line in &wanted {
        if !lines.contains(&line.as_str()) {
            lines.push(line);
        }
    }
    if text.lines().eq(lines.iter().copied()) {
        return text.to_string();
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn parsed(text: &str) -> Result<Table, String> {
    text.parse::<Table>()
        .map_err(|e| format!("not valid TOML ({})", e.message()))
}

fn roots(table: &Table) -> Result<Option<Vec<String>>, String> {
    let Some(section) = table.get(TABLE) else {
        return Ok(None);
    };
    let section = section
        .as_table()
        .ok_or(format!("{TABLE} is not a table"))?;
    let Some(list) = section.get(KEY) else {
        return Ok(Some(Vec::new()));
    };
    list.as_array()
        .ok_or(format!("{TABLE}.{KEY} is not a list"))?
        .iter()
        .map(|v| {
            v.as_str()
                .map(String::from)
                .ok_or(format!("{TABLE}.{KEY} holds a value that is not text"))
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn is_header(line: &str) -> bool {
    line.trim_start().starts_with('[')
}

fn is_key(line: &str, key: &str) -> bool {
    line.trim_start()
        .strip_prefix(key)
        .is_some_and(|rest| rest.trim_start().starts_with('='))
}

// The index of the line that closes the array which starts on `start`.
fn array_end(lines: &[&str], start: usize) -> Result<usize, String> {
    let mut depth = 0i32;
    for (i, line) in lines.iter().enumerate().skip(start) {
        let mut quote: Option<char> = None;
        let mut escaped = false;
        for c in line.chars() {
            match quote {
                Some(q) => {
                    if escaped {
                        escaped = false;
                    } else if c == '\\' && q == '"' {
                        escaped = true;
                    } else if c == q {
                        quote = None;
                    }
                }
                None => match c {
                    '"' | '\'' => quote = Some(c),
                    '#' => break,
                    '[' => depth += 1,
                    ']' => depth -= 1,
                    _ => {}
                },
            }
        }
        if depth == 0 {
            return Ok(i);
        }
    }
    Err(format!("{TABLE}.{KEY} has no end"))
}

// The file is edited as text, so the owner's comments and order stay. Only
// the `writable_roots` line changes, and a parse of the result proves it.
pub fn config_updated(text: &str, root: &str) -> Result<String, String> {
    let before = parsed(text)?;
    let current = roots(&before)?;
    if current
        .as_ref()
        .is_some_and(|r| r.iter().any(|x| x == root))
    {
        return Ok(text.to_string());
    }
    let mut all = current.clone().unwrap_or_default();
    all.push(root.to_string());
    let value = Value::Array(all.iter().cloned().map(Value::String).collect());
    let line = format!("{KEY} = {value}");

    let lines: Vec<&str> = text.lines().collect();
    let header = lines
        .iter()
        .position(|l| l.split('#').next().unwrap_or("").trim() == format!("[{TABLE}]"));
    let mut out: Vec<&str> = lines.clone();
    match (current.is_some(), header) {
        (false, _) => {
            if !out.is_empty() && !out.last().is_some_and(|l| l.trim().is_empty()) {
                out.push("");
            }
            out.push("[sandbox_workspace_write]");
            out.push(&line);
        }
        (true, None) => {
            return Err(format!(
                "{TABLE} is not a [{TABLE}] table in this file, so add {root} to {KEY} by hand"
            ));
        }
        (true, Some(h)) => {
            let end = lines[h + 1..]
                .iter()
                .position(|l| is_header(l))
                .map_or(lines.len(), |p| h + 1 + p);
            match lines[h + 1..end].iter().position(|l| is_key(l, KEY)) {
                None => out.insert(h + 1, &line),
                Some(p) => {
                    let start = h + 1 + p;
                    let stop = array_end(&lines, start)?;
                    out.splice(start..=stop, [line.as_str()]);
                }
            }
        }
    }
    let mut new = out.join("\n");
    new.push('\n');

    let mut expected = before;
    let section = expected
        .entry(TABLE)
        .or_insert_with(|| Value::Table(Table::new()))
        .as_table_mut()
        .ok_or(format!("{TABLE} is not a table"))?;
    section.insert(KEY.to_string(), value);
    if parsed(&new).ok() != Some(expected) {
        return Err(format!(
            "the edit of {TABLE}.{KEY} changed more than that key, so add {root} by hand"
        ));
    }
    Ok(new)
}

pub fn present(config: &str, rules_text: &str, root: &str) -> Vec<(&'static str, bool)> {
    let store = parsed(config)
        .ok()
        .and_then(|t| roots(&t).ok().flatten())
        .is_some_and(|r| r.iter().any(|x| x == root));
    let wanted = rules();
    let az = wanted.iter().all(|w| rules_text.lines().any(|l| l == w));
    vec![("store", store), ("az", az)]
}
