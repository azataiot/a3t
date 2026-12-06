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

// Each line with whether Codex reads it as code. A line inside a
// triple-quoted string is text, so a rule there has no effect.
fn active_lines(text: &str) -> Vec<(&str, bool)> {
    let mut open: Option<&str> = None;
    text.lines()
        .map(|line| {
            let active = open.is_none();
            let mut rest = line;
            loop {
                let next = ["\"\"\"", "'''"]
                    .into_iter()
                    .filter(|d| open.is_none_or(|o| o == *d))
                    .filter_map(|d| rest.find(d).map(|at| (at, d)))
                    .min();
                let Some((at, delimiter)) = next else { break };
                open = if open.is_some() {
                    None
                } else {
                    Some(delimiter)
                };
                rest = &rest[at + delimiter.len()..];
            }
            (line, active)
        })
        .collect()
}

fn owned(line: &str) -> bool {
    line.trim_end().ends_with(MARKER)
}

pub fn rules_updated(text: &str) -> String {
    let wanted = rules();
    let mut lines: Vec<(&str, bool)> = active_lines(text)
        .into_iter()
        .filter(|(l, active)| !active || !owned(l) || wanted.iter().any(|w| w == l))
        .collect();
    for line in &wanted {
        if !lines.iter().any(|(l, active)| *active && l == line) {
            lines.push((line, true));
        }
    }
    if text.lines().eq(lines.iter().map(|(l, _)| *l)) {
        return text.to_string();
    }
    let mut out: String = lines.iter().map(|(l, _)| *l).collect::<Vec<_>>().join("\n");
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

// The lines with the root put into the table whose header is on line `h`.
// The root goes first in the list, just after its `[`, so the other values,
// their comments and the line breaks stay as they are.
fn edit_at(lines: &[&str], h: usize, root: &str, empty: bool) -> Option<Vec<String>> {
    let quoted = Value::String(root.to_string()).to_string();
    let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
    let end = lines[h + 1..]
        .iter()
        .position(|l| is_header(l))
        .map_or(lines.len(), |p| h + 1 + p);
    match lines[h + 1..end].iter().position(|l| is_key(l, KEY)) {
        None => out.insert(h + 1, format!("{KEY} = [{quoted}]")),
        Some(p) => {
            let line = lines[h + 1 + p];
            let open = line.find('=')? + line[line.find('=')?..].find('[')?;
            let gap = if empty { "" } else { ", " };
            out[h + 1 + p] = format!("{}{quoted}{gap}{}", &line[..=open], &line[open + 1..]);
        }
    }
    Some(out)
}

// The file is edited as text, so the owner's comments, order and line ends
// stay. A parse of the result must show that only the list changed.
pub fn config_updated(text: &str, root: &str) -> Result<String, String> {
    let before = parsed(text)?;
    let current = roots(&before)?;
    if current
        .as_ref()
        .is_some_and(|r| r.iter().any(|x| x == root))
    {
        return Ok(text.to_string());
    }
    let mut all = vec![root.to_string()];
    all.extend(current.clone().unwrap_or_default());
    let mut expected = before;
    expected
        .entry(TABLE)
        .or_insert_with(|| Value::Table(Table::new()))
        .as_table_mut()
        .ok_or(format!("{TABLE} is not a table"))?
        .insert(
            KEY.to_string(),
            Value::Array(all.into_iter().map(Value::String).collect()),
        );

    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let last = if text.is_empty() || text.ends_with('\n') {
        newline
    } else {
        ""
    };
    let lines: Vec<&str> = text.lines().collect();
    let candidates: Vec<Vec<String>> = match &current {
        None => {
            let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
            if out.last().is_some_and(|l| !l.trim().is_empty()) {
                out.push(String::new());
            }
            out.push(format!("[{TABLE}]"));
            out.push(format!("{KEY} = [{}]", Value::String(root.to_string())));
            vec![out]
        }
        // A header line can also sit inside a string. The parse below keeps
        // only the edit of the real table.
        Some(present) => lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.split('#').next().unwrap_or("").trim() == format!("[{TABLE}]"))
            .filter_map(|(h, _)| edit_at(&lines, h, root, present.is_empty()))
            .collect(),
    };
    candidates
        .into_iter()
        .map(|out| format!("{}{last}", out.join(newline)))
        .find(|new| parsed(new).ok().as_ref() == Some(&expected))
        .ok_or(format!(
            "no edit of {TABLE}.{KEY} changes only that list, so add {root} by hand"
        ))
}

pub fn present(config: &str, rules_text: &str, root: &str) -> Vec<(&'static str, bool)> {
    let store = parsed(config)
        .ok()
        .and_then(|t| roots(&t).ok().flatten())
        .is_some_and(|r| r.iter().any(|x| x == root));
    let active = active_lines(rules_text);
    let az = rules()
        .iter()
        .all(|w| active.iter().any(|(l, on)| *on && l == w));
    vec![("store", store), ("az", az)]
}
