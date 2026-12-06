use pulldown_cmark_escape::escape_html;
use std::sync::OnceLock;
use syntect::highlighting::{Theme, ThemeSet};
use syntect::html::{IncludeBackground, styled_line_to_highlighted_html};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

struct Highlighter {
    syntaxes: SyntaxSet,
    theme: Theme,
}

static HIGHLIGHTER: OnceLock<Highlighter> = OnceLock::new();

fn highlighter() -> &'static Highlighter {
    HIGHLIGHTER.get_or_init(|| {
        let syntaxes = SyntaxSet::load_defaults_newlines();
        let themes = ThemeSet::load_defaults();
        let theme = themes
            .themes
            .get("InspiredGitHub")
            .cloned()
            .unwrap_or_else(|| themes.themes.into_values().next().unwrap_or_default());
        Highlighter { syntaxes, theme }
    })
}

fn lang_token(info: &str) -> &str {
    info.split_whitespace().next().unwrap_or("").trim()
}

pub fn render_code_block(info: &str, code: &str) -> String {
    let lang = lang_token(info);
    let mut out = String::new();
    let mut escaped_lang = String::new();
    let _ = escape_html(&mut escaped_lang, lang);

    // Mermaid fences stay plain `<pre><code class="language-mermaid">` so
    // the Mermaid script finds and renders them into SVGs.
    if lang.eq_ignore_ascii_case("mermaid") {
        out.push_str("<pre><code class=\"language-mermaid\">");
        let _ = escape_html(&mut out, code);
        out.push_str("</code></pre>\n");
        return out;
    }

    out.push_str("<div class=\"code-block\"");
    if !lang.is_empty() {
        out.push_str(" data-lang=\"");
        out.push_str(&escaped_lang);
        out.push('"');
    }
    let metadata =
        shlex::split(info.trim_start().strip_prefix(lang).unwrap_or("")).unwrap_or_default();
    if lang.eq_ignore_ascii_case("diff") && metadata.iter().any(|word| word == "viewer=pierre") {
        out.push_str(" data-pierre-patch");
    }
    out.push_str("><div class=\"code-head\">");
    if let Some(path) = metadata
        .iter()
        .find_map(|word| word.strip_prefix("path="))
        .filter(|path| !path.is_empty())
    {
        out.push_str("<span class=\"code-path\">");
        let _ = escape_html(&mut out, path);
        out.push_str("</span>");
    }
    if !lang.is_empty() {
        out.push_str("<span class=\"code-lang\">");
        out.push_str(&escaped_lang);
        out.push_str("</span>");
    } else {
        out.push_str("<span class=\"code-lang\">text</span>");
    }
    out.push_str(
        "<button type=\"button\" class=\"code-copy\" data-copy-code>Copy</button></div><pre><code",
    );
    if !lang.is_empty() {
        out.push_str(" class=\"language-");
        out.push_str(&escaped_lang);
        out.push('"');
    }
    out.push('>');

    let hl = highlighter();
    let syntax = (!lang.is_empty()).then(|| {
        hl.syntaxes
            .find_syntax_by_token(lang)
            .or_else(|| hl.syntaxes.find_syntax_by_extension(lang))
    });
    if let Some(Some(syntax)) = syntax {
        let mut h = syntect::easy::HighlightLines::new(syntax, &hl.theme);
        for line in LinesWithEndings::from(code) {
            match h.highlight_line(line, &hl.syntaxes) {
                Ok(ranges) => {
                    if let Ok(html) =
                        styled_line_to_highlighted_html(&ranges, IncludeBackground::No)
                    {
                        out.push_str(&html);
                    } else {
                        let _ = escape_html(&mut out, line);
                    }
                }
                Err(_) => {
                    let _ = escape_html(&mut out, line);
                }
            }
        }
    } else {
        let _ = escape_html(&mut out, code);
    }

    out.push_str("</code></pre></div>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn highlights_rust_escapes_scripts_and_leaves_mermaid_plain() {
        let rust = render_code_block(
            "rust",
            "fn main() { let x = \"<script>alert(1)</script>\"; }\n",
        );
        assert!(rust.contains("class=\"code-block\""), "{rust}");
        assert!(rust.contains("data-copy-code"), "{rust}");
        assert!(rust.contains("<span style=\"color:"), "{rust}");
        assert!(!rust.contains("<script>alert(1)"), "{rust}");

        let mermaid = render_code_block("mermaid", "flowchart LR\n  A --> B\n");
        assert!(mermaid.contains("<pre><code class=\"language-mermaid\">"));
        assert!(!mermaid.contains("data-copy-code"));
    }
}
