use crate::docs::{
    Listed, case_twin, check_part, entry_names, is_link, kind_dir, real_dir, write_atomic,
};
use crate::{Error, Home, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sheet {
    #[serde(skip)]
    pub name: String,
    pub title: String,
    pub tabs: Vec<String>,
}

fn sheet_dir(home: &Home, project: &str, name: &str) -> Result<PathBuf> {
    check_part(name)?;
    let sheets = kind_dir(home, project, "sheets")?;
    if is_link(&sheets) {
        return Err(Error::not_found(format!(
            "{} is a symlink",
            sheets.display()
        )));
    }
    Ok(sheets.join(name))
}

fn load(home: &Home, project: &str, name: &str) -> Result<Option<Sheet>> {
    let dir = sheet_dir(home, project, name)?;
    if !real_dir(&dir)? {
        return Ok(None);
    }
    let file = dir.join("sheet.toml");
    let bad = |e: &dyn std::fmt::Display| Error::new(format!("{}: {e}", file.display()));
    match std::fs::symlink_metadata(&file) {
        Ok(m) if m.file_type().is_symlink() => {
            return Err(Error::not_found(format!("{} is a symlink", file.display())));
        }
        Ok(m) if !m.is_file() => return Ok(None),
        Ok(_) => {}
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(None);
        }
        Err(e) => return Err(bad(&e)),
    }
    let text = std::fs::read_to_string(&file).map_err(|e| bad(&e))?;
    // The parse error's own text quotes the source line, which can hold a
    // path or private text that the web view must not show.
    let mut sheet: Sheet = toml::from_str(&text).map_err(|e| bad(&e.message()))?;
    sheet.name = name.to_string();
    sheet.tabs.retain(|t| check_part(t).is_ok());
    Ok(Some(sheet))
}

pub fn set(home: &Home, project: &str, name: &str, tab: &str, csv: &str) -> Result<()> {
    check_part(tab)?;
    let dir = sheet_dir(home, project, name)?;
    if is_link(&dir) {
        return Err(Error::new(format!("{} is a symlink", dir.display())));
    }
    let names = entry_names(dir.parent().unwrap_or(&dir))?;
    case_twin(name, names.iter().map(String::as_str))?;
    std::fs::create_dir_all(&dir)?;
    let mut sheet = load(home, project, name)?.unwrap_or(Sheet {
        name: name.to_string(),
        title: name.to_string(),
        tabs: Vec::new(),
    });
    case_twin(tab, sheet.tabs.iter().map(String::as_str))?;
    let new_tab = !sheet.tabs.iter().any(|t| t == tab);
    if new_tab {
        sheet.tabs.push(tab.to_string());
    }
    // A new tab enters the manifest only after its CSV is written, and an
    // existing tab's CSV is replaced whole, so no failure loses data.
    write_atomic(&dir.join(format!("{tab}.csv")), csv)?;
    if new_tab {
        let text = toml::to_string(&sheet).map_err(|e| Error::new(e.to_string()))?;
        write_atomic(&dir.join("sheet.toml"), &text)?;
    }
    Ok(())
}

pub fn list(home: &Home, project: &str) -> Result<Listed<Sheet>> {
    let dir = kind_dir(home, project, "sheets")?;
    if !real_dir(&dir)? {
        return Ok(Listed::default());
    }
    let mut out = Listed::default();
    let read = |e: std::io::Error| format!("{}: {e}", dir.display());
    for entry in std::fs::read_dir(&dir).map_err(|e| Error::new(read(e)))? {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                out.unreadable.push(read(e));
                continue;
            }
        };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if check_part(&name).is_err() {
            continue;
        }
        match load(home, project, &name) {
            Ok(Some(sheet)) => out.items.push(sheet),
            Ok(None) => {}
            Err(e) => out.unreadable.push(e.to_string()),
        }
    }
    out.items.sort_by(|a, b| a.name.cmp(&b.name));
    out.unreadable.sort();
    Ok(out)
}

pub fn find(home: &Home, project: &str, name: &str) -> Result<Sheet> {
    load(home, project, name)?
        .ok_or_else(|| Error::not_found(format!("{project} has no sheet {name:?}")))
}

// The project folder and the sheet name as stored on disk, since a name
// that was asked can differ from them in case.
pub fn stored_names(home: &Home, project: &str, name: &str) -> (String, String) {
    let dir = crate::docs::stored_path(home, &home.project(project).join("sheets").join(name));
    let part = |p: Option<&std::path::Path>, asked: &str| {
        p.and_then(std::path::Path::file_name)
            .map_or_else(|| asked.to_string(), |n| n.to_string_lossy().into_owned())
    };
    (
        part(dir.parent().and_then(std::path::Path::parent), project),
        part(Some(&dir), name),
    )
}

// The CSV file of one tab. A symlink is refused, so a read never leaves the
// store.
pub fn tab_file(home: &Home, project: &str, name: &str, tab: &str) -> Result<PathBuf> {
    let sheet = find(home, project, name)?;
    if !sheet.tabs.iter().any(|t| t == tab) {
        return Err(Error::not_found(format!("sheet {name} has no tab {tab:?}")));
    }
    let path = sheet_dir(home, project, name)?.join(format!("{tab}.csv"));
    if is_link(&path) {
        return Err(Error::not_found(format!("{} is a symlink", path.display())));
    }
    Ok(path)
}

pub fn read_tab(home: &Home, project: &str, name: &str, tab: &str) -> Result<String> {
    let path = tab_file(home, project, name, tab)?;
    std::fs::read_to_string(&path).map_err(|e| Error::io(&path, e))
}

// RFC 4180: a quoted field may hold commas, newlines and doubled quotes.
pub fn parse_csv(text: &str) -> Vec<Vec<String>> {
    parse_delimited(text, ',', true)
}

pub fn parse_delimited(text: &str, delimiter: char, complete: bool) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut started = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            (true, '"') => quoted = false,
            (true, c) => field.push(c),
            (false, '"') if field.is_empty() => {
                quoted = true;
                started = true;
            }
            (false, c) if c == delimiter => {
                row.push(std::mem::take(&mut field));
                started = true;
            }
            (false, '\r') if chars.peek() == Some(&'\n') => {}
            (false, '\n') => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                started = false;
            }
            (false, c) => {
                field.push(c);
                started = true;
            }
        }
    }
    if started && complete {
        row.push(field);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::parse_csv;

    #[test]
    fn quoted_fields_keep_commas_quotes_and_newlines() {
        let rows = parse_csv("a,b\r\n\"x, y\",\"say \"\"hi\"\"\nnow\"\n,\n");
        assert_eq!(
            rows,
            vec![
                vec!["a", "b"],
                vec!["x, y", "say \"hi\"\nnow"],
                vec!["", ""],
            ]
        );
    }

    #[test]
    fn a_last_record_of_one_empty_quoted_field_is_kept() {
        assert_eq!(parse_csv("value\r\n\"\""), vec![vec!["value"], vec![""]]);
    }
}
