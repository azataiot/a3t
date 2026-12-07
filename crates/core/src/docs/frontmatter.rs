use super::{Doc, is_link, write_atomic};
use crate::{Error, Result};
use std::collections::BTreeMap;

fn split_frontmatter(text: &str) -> Option<(&str, &str)> {
    let rest = text
        .strip_prefix("---\r\n")
        .or_else(|| text.strip_prefix("---\n"))?;
    let mut offset = 0;
    for chunk in rest.split_inclusive('\n') {
        let line = chunk.trim_end_matches(['\r', '\n']);
        if line == "---" {
            let fm = &rest[..offset];
            let after = &rest[offset + chunk.len()..];
            return Some((fm, after));
        }
        offset += chunk.len();
    }
    let tail = &rest[offset..];
    if tail.trim_end_matches('\r') == "---" {
        return Some((&rest[..offset], ""));
    }
    None
}

fn strip_quotes(value: &str) -> &str {
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

pub fn frontmatter(text: &str) -> BTreeMap<String, String> {
    let mut meta = BTreeMap::new();
    let Some((fm, _)) = split_frontmatter(text) else {
        return meta;
    };
    let mut list_key: Option<String> = None;
    let mut list_items: Vec<String> = Vec::new();
    let flush =
        |key: &mut Option<String>, items: &mut Vec<String>, meta: &mut BTreeMap<String, String>| {
            if let Some(k) = key.take()
                && !items.is_empty()
            {
                meta.insert(k, std::mem::take(items).join(", "));
            } else {
                items.clear();
            }
        };
    for raw in fm.lines() {
        let line = raw.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix([' ', '\t']) {
            if list_key.is_some()
                && let Some(item) = rest.trim_start().strip_prefix("- ")
            {
                let item = item.split(" #").next().unwrap_or(item).trim();
                let item = strip_quotes(item);
                if !item.is_empty() {
                    list_items.push(item.to_string());
                }
            }
            continue;
        }
        flush(&mut list_key, &mut list_items, &mut meta);
        if let Some((key, value)) = line.split_once(':') {
            let key = key.trim().to_string();
            let value = value.trim();
            if value.is_empty() {
                list_key = Some(key);
            } else {
                meta.insert(key, strip_quotes(value).to_string());
            }
        }
    }
    flush(&mut list_key, &mut list_items, &mut meta);
    meta
}

// A doc in one of these states, or with one of these dispositions, needs no
// more work. Every other doc is active, also a partial one.
const FINISHED: [&str; 4] = ["done", "final", "declined", "superseded"];
const FINISHED_DISPOSITIONS: [&str; 2] = ["archive", "superseded"];

pub fn is_finished(status: &str, disposition: &str) -> bool {
    FINISHED.iter().any(|f| same_value(f, status))
        || FINISHED_DISPOSITIONS
            .iter()
            .any(|f| same_value(f, disposition))
}

/// The one comparison of a frontmatter value, such as `type:` or
/// `disposition:`, with a wanted value: trimmed and case-insensitive.
pub fn same_value(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

impl Doc {
    pub fn is_finished(&self) -> bool {
        let field = |key: &str| self.meta.get(key).map(String::as_str).unwrap_or("");
        is_finished(field("status"), field("disposition"))
    }
}

pub fn body(text: &str) -> &str {
    split_frontmatter(text)
        .map(|(_, after)| after.trim_start_matches(['\r', '\n']))
        .unwrap_or(text)
}

// Updates frontmatter `status:` when the doc is currently in review (`draft`
// or `awaiting_approval`). Leaves any other status or doc without frontmatter
// untouched.
pub fn set_status_if_in_review(doc: &Doc, new_status: &str) -> Result<bool> {
    if is_link(&doc.path) {
        return Err(Error::new("the doc is a symlink"));
    }
    let text = std::fs::read_to_string(&doc.path)?;
    let Some((fm, after)) = split_frontmatter(&text) else {
        return Ok(false);
    };
    let eol = if text.starts_with("---\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut changed = false;
    let mut out_lines = Vec::new();
    for line in fm.lines() {
        if let Some((key, value)) = line.split_once(':')
            && !key.starts_with(' ')
            && key.trim() == "status"
        {
            let cur = strip_quotes(value.trim());
            if matches!(cur, "draft" | "awaiting_approval") {
                out_lines.push(format!("status: {new_status}"));
                changed = true;
                continue;
            }
        }
        out_lines.push(line.to_string());
    }
    if !changed {
        return Ok(false);
    }
    let closing = if after.is_empty() && !text.ends_with('\n') {
        format!("{eol}---")
    } else {
        format!("{eol}---{eol}")
    };
    let updated = format!("---{eol}{}{closing}{after}", out_lines.join(eol));
    write_atomic(&doc.path, &updated)?;
    Ok(true)
}
