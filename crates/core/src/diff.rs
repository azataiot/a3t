use crate::docs::{self, Doc};
use pulldown_cmark_escape::escape_html;
use similar::{ChangeTag, TextDiff};

#[derive(Debug, Clone)]
pub struct DiffStats {
    pub added: usize,
    pub removed: usize,
}

impl DiffStats {
    pub fn changed(&self) -> bool {
        self.added > 0 || self.removed > 0
    }
}

#[derive(Debug, Clone)]
pub struct DocDiff {
    pub stats: DiffStats,
    pub rendered_html: String,
    pub raw_html: String,
}

pub fn stats(old_markdown: &str, new_markdown: &str) -> DiffStats {
    let old = docs::body(old_markdown);
    let new = docs::body(new_markdown);
    let diff = TextDiff::from_lines(old, new);
    let mut added = 0;
    let mut removed = 0;
    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Insert => added += 1,
            ChangeTag::Delete => removed += 1,
            ChangeTag::Equal => {}
        }
    }
    DiffStats { added, removed }
}

pub fn diff_markdown(old_markdown: &str, new_markdown: &str, docs_url: &str, doc: &Doc) -> DocDiff {
    let old = docs::body(old_markdown);
    let new = docs::body(new_markdown);
    let stats = stats(old_markdown, new_markdown);
    let raw_html = render_raw_diff(old, new);
    let rendered_html = render_block_diff(old, new, docs_url, doc);
    DocDiff {
        stats,
        rendered_html,
        raw_html,
    }
}

fn render_raw_diff(old: &str, new: &str) -> String {
    let diff = TextDiff::from_lines(old, new);
    let mut out = String::from("<div class=\"raw-diff\">");
    let mut any = false;
    for group in diff.grouped_ops(3) {
        any = true;
        out.push_str("<div class=\"diff-hunk\" data-diff-hunk>");
        for op in group {
            for change in diff.iter_inline_changes(&op) {
                let (cls, sign) = match change.tag() {
                    ChangeTag::Delete => ("diff-line diff-del", "-"),
                    ChangeTag::Insert => ("diff-line diff-add", "+"),
                    ChangeTag::Equal => ("diff-line diff-ctx", " "),
                };
                let old_no = change
                    .old_index()
                    .map(|i| (i + 1).to_string())
                    .unwrap_or_default();
                let new_no = change
                    .new_index()
                    .map(|i| (i + 1).to_string())
                    .unwrap_or_default();
                out.push_str("<div class=\"");
                out.push_str(cls);
                out.push_str("\"><span class=\"dl-no\">");
                out.push_str(&old_no);
                out.push_str("</span><span class=\"dl-no\">");
                out.push_str(&new_no);
                out.push_str("</span><span class=\"dl-sign\">");
                out.push_str(sign);
                out.push_str("</span><span class=\"dl-code\">");
                for (emphasized, value) in change.iter_strings_lossy() {
                    let trimmed = value.trim_end_matches('\n');
                    if emphasized && change.tag() != ChangeTag::Equal {
                        let tag = if change.tag() == ChangeTag::Insert {
                            "ins"
                        } else {
                            "del"
                        };
                        out.push('<');
                        out.push_str(tag);
                        out.push('>');
                        let _ = escape_html(&mut out, trimmed);
                        out.push_str("</");
                        out.push_str(tag);
                        out.push('>');
                    } else {
                        let _ = escape_html(&mut out, trimmed);
                    }
                }
                out.push_str("</span></div>");
            }
        }
        out.push_str("</div>");
    }
    if !any {
        out.push_str("<p class=\"diff-empty\">No changes since this round.</p>");
    }
    out.push_str("</div>");
    out
}

fn fence_open(trimmed: &str) -> Option<(char, usize)> {
    let ch = trimmed.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let len = trimmed.chars().take_while(|&c| c == ch).count();
    if len < 3 || (ch == '`' && trimmed[len..].contains('`')) {
        return None;
    }
    Some((ch, len))
}

fn fence_closes(trimmed: &str, ch: char, open_len: usize) -> bool {
    let len = trimmed.chars().take_while(|&c| c == ch).count();
    len >= open_len && trimmed[len..].trim().is_empty()
}

// Split markdown body into top-level logical blocks while keeping fenced code
// blocks intact so a blank line inside a code fence stays in one block.
fn split_blocks(body: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current = Vec::new();
    let mut in_fence: Option<(char, usize)> = None;

    for line in body.lines() {
        let trimmed = line.trim_start();
        if let Some((ch, open_len)) = in_fence {
            current.push(line);
            if fence_closes(trimmed, ch, open_len) {
                in_fence = None;
            }
            continue;
        }
        if let Some(fence) = fence_open(trimmed) {
            if !current.is_empty() {
                blocks.push(current.join("\n"));
                current.clear();
            }
            in_fence = Some(fence);
            current.push(line);
            continue;
        }
        if trimmed.is_empty() {
            if !current.is_empty() {
                blocks.push(current.join("\n"));
                current.clear();
            }
        } else {
            current.push(line);
        }
    }
    if !current.is_empty() {
        blocks.push(current.join("\n"));
    }
    blocks
}

fn is_plain_paragraph(block: &str) -> bool {
    let first = block.trim_start();
    !(first.starts_with("```")
        || first.starts_with("~~~")
        || first.starts_with('|')
        || first.starts_with(":::")
        || first.starts_with('#')
        || first.starts_with("- ")
        || first.starts_with("* ")
        || first.starts_with("> "))
}

fn word_tokens(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some(&(start, c)) = chars.peek() {
        if c.is_alphanumeric() || c == '_' {
            chars.next();
            let mut end = start + c.len_utf8();
            while let Some(&(i, nc)) = chars.peek() {
                if nc.is_alphanumeric() || nc == '_' {
                    chars.next();
                    end = i + nc.len_utf8();
                } else {
                    break;
                }
            }
            out.push(&text[start..end]);
        } else if c.is_whitespace() {
            chars.next();
            let mut end = start + c.len_utf8();
            while let Some(&(i, nc)) = chars.peek() {
                if nc.is_whitespace() {
                    chars.next();
                    end = i + nc.len_utf8();
                } else {
                    break;
                }
            }
            out.push(&text[start..end]);
        } else {
            chars.next();
            out.push(&text[start..start + c.len_utf8()]);
        }
    }
    out
}

fn render_inline_word_diff(old_block: &str, new_block: &str) -> String {
    let old_toks = word_tokens(old_block);
    let new_toks = word_tokens(new_block);
    let diff = TextDiff::from_slices(&old_toks, &new_toks);
    let mut out = String::from("<div class=\"diff-block diff-mod\" data-diff-hunk><p>");
    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Equal => {
                let _ = escape_html(&mut out, change.value());
            }
            ChangeTag::Insert => {
                out.push_str("<ins class=\"diff-ins\">");
                let _ = escape_html(&mut out, change.value());
                out.push_str("</ins>");
            }
            ChangeTag::Delete => {
                out.push_str("<del class=\"diff-del\">");
                let _ = escape_html(&mut out, change.value());
                out.push_str("</del>");
            }
        }
    }
    out.push_str("</p></div>");
    out
}

fn render_block_diff(old: &str, new: &str, docs_url: &str, doc: &Doc) -> String {
    let old_blocks = split_blocks(old);
    let new_blocks = split_blocks(new);
    let old_refs: Vec<&str> = old_blocks.iter().map(String::as_str).collect();
    let new_refs: Vec<&str> = new_blocks.iter().map(String::as_str).collect();
    let diff = TextDiff::from_slices(&old_refs, &new_refs);
    let mut out = String::from("<div class=\"rendered-diff prose\">");

    let ops = diff.ops();
    for op in ops {
        match op {
            similar::DiffOp::Equal { new_index, len, .. } => {
                for block in &new_blocks[*new_index..*new_index + *len] {
                    out.push_str(&docs::render_diff_block(block, docs_url, doc));
                }
            }
            similar::DiffOp::Insert {
                new_index, new_len, ..
            } => {
                out.push_str("<div class=\"diff-block diff-added\" data-diff-hunk>");
                for block in &new_blocks[*new_index..*new_index + *new_len] {
                    out.push_str(&docs::render_diff_block(block, docs_url, doc));
                }
                out.push_str("</div>");
            }
            similar::DiffOp::Delete {
                old_index, old_len, ..
            } => {
                out.push_str("<div class=\"diff-block diff-removed\" data-diff-hunk>");
                for block in &old_blocks[*old_index..*old_index + *old_len] {
                    out.push_str(&docs::render_diff_block(block, docs_url, doc));
                }
                out.push_str("</div>");
            }
            similar::DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                let paired = (*old_len).min(*new_len);
                for k in 0..paired {
                    let old_b = &old_blocks[*old_index + k];
                    let new_b = &new_blocks[*new_index + k];
                    if is_plain_paragraph(old_b) && is_plain_paragraph(new_b) {
                        out.push_str(&render_inline_word_diff(old_b, new_b));
                    } else {
                        out.push_str("<div class=\"diff-block diff-removed\" data-diff-hunk>");
                        out.push_str(&docs::render_diff_block(old_b, docs_url, doc));
                        out.push_str("</div><div class=\"diff-block diff-added\" data-diff-hunk>");
                        out.push_str(&docs::render_diff_block(new_b, docs_url, doc));
                        out.push_str("</div>");
                    }
                }
                if *old_len > paired {
                    out.push_str("<div class=\"diff-block diff-removed\" data-diff-hunk>");
                    for block in &old_blocks[*old_index + paired..*old_index + *old_len] {
                        out.push_str(&docs::render_diff_block(block, docs_url, doc));
                    }
                    out.push_str("</div>");
                }
                if *new_len > paired {
                    out.push_str("<div class=\"diff-block diff-added\" data-diff-hunk>");
                    for block in &new_blocks[*new_index + paired..*new_index + *new_len] {
                        out.push_str(&docs::render_diff_block(block, docs_url, doc));
                    }
                    out.push_str("</div>");
                }
            }
        }
    }

    out.push_str("</div>");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    fn sample_doc() -> Doc {
        Doc {
            name: "plan".to_string(),
            path: PathBuf::from("plan.md"),
            meta: BTreeMap::new(),
        }
    }

    #[test]
    fn computes_stats_word_diff_and_raw_diff() {
        let old = "---\ntitle: P\n---\n\n# Plan\n\nRows move in batches of 500.\n";
        let new = "---\ntitle: P\n---\n\n# Plan\n\nRows move in batches of 200.\n\nNew step.\n";
        let d = diff_markdown(old, new, "/p/myapp/docs", &sample_doc());
        assert!(d.stats.added >= 2 && d.stats.removed >= 1);
        assert!(
            d.rendered_html
                .contains("<del class=\"diff-del\">500</del>")
        );
        assert!(
            d.rendered_html
                .contains("<ins class=\"diff-ins\">200</ins>")
        );
        assert!(d.rendered_html.contains("diff-added"));
        assert!(d.raw_html.contains("diff-del") && d.raw_html.contains("diff-add"));

        let q_old = ":::question\nPick one\n- [ ] A\n:::\n";
        let q_new = ":::question\nPick one\n- [ ] A\n- [ ] B\n:::\n";
        let qd = diff_markdown(q_old, q_new, "/p/myapp/docs", &sample_doc());
        assert!(!qd.rendered_html.contains("A3TQUESTIONBLOCKTOKEN"));
    }
}
