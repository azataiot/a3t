// A dotenv parser that follows python-dotenv 1.2.2 (`dotenv/parser.py`).
// Where python-dotenv would change a value in silence or skip a line with a
// warning, this parser stops with the line number instead.
use super::store::check_name;
use crate::{Error, Result};
use std::collections::BTreeMap;

pub struct Entry {
    pub name: String,
    pub value: Option<String>,
}

// python-dotenv expands this form in every value, quoted or not.
const VARIABLE: &str = r"\$\{[^}:]*(?::-[^}]*)?\}";

// Python's `\s` and `str.isspace` also hold the four separator controls.
fn space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

fn inline_space(c: char) -> bool {
    space(c) && c != '\n'
}

struct Reader {
    chars: Vec<char>,
    pos: usize,
    line: usize,
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
        }
        Some(c)
    }

    fn skip_while(&mut self, f: impl Fn(char) -> bool) {
        while self.peek().is_some_and(&f) {
            self.bump();
        }
    }

    fn take_while(&mut self, f: impl Fn(char) -> bool) -> String {
        let start = self.pos;
        self.skip_while(f);
        self.chars[start..self.pos].iter().collect()
    }

    // The body of a quoted value, as the python-dotenv regex `Q((?:\\Q|[^Q])*)Q`
    // matches it: the first quote that no backslash escapes closes it. With no
    // such quote, the regex backtracks to the last escaped quote.
    fn quoted(&mut self, quote: char) -> Option<String> {
        let open = (self.pos, self.line);
        self.bump();
        let start = self.pos;
        let mut last_pair = None;
        loop {
            match self.peek() {
                None => break,
                Some(c) if c == quote => {
                    let body = self.chars[start..self.pos].iter().collect();
                    self.bump();
                    return Some(body);
                }
                Some('\\') if self.at(1) == Some(quote) => {
                    last_pair = Some(self.pos + 1);
                    self.bump();
                    self.bump();
                }
                Some(_) => {
                    self.bump();
                }
            }
        }
        let close = last_pair?;
        let body: String = self.chars[start..close].iter().collect();
        self.pos = open.0;
        self.line = open.1;
        while self.pos <= close {
            self.bump();
        }
        Some(body)
    }
}

fn decode(body: &str, escapes: &str) -> String {
    let mut out = String::new();
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('\\', Some(&next)) if escapes.contains(next) => {
                chars.next();
                out.push(match next {
                    'a' => '\x07',
                    'b' => '\x08',
                    'f' => '\x0c',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'v' => '\x0b',
                    other => other,
                });
            }
            _ => out.push(c),
        }
    }
    out
}

fn unquoted(reader: &mut Reader) -> String {
    let part: Vec<char> = reader.take_while(|c| c != '\n').chars().collect();
    let mut end = part.len();
    let mut i = 0;
    while i < part.len() {
        if space(part[i]) {
            let mut j = i;
            while j < part.len() && space(part[j]) {
                j += 1;
            }
            if part.get(j) == Some(&'#') {
                end = i;
                break;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    let value: String = part[..end].iter().collect();
    value.trim_end_matches(space).to_string()
}

fn value(reader: &mut Reader, line: usize) -> Result<String> {
    let unterminated = || Error::new(format!("line {line}: a quoted value has no closing quote"));
    match reader.peek() {
        Some('\'') => {
            let body = reader.quoted('\'').ok_or_else(unterminated)?;
            Ok(decode(&body, "\\'"))
        }
        Some('"') => {
            let body = reader.quoted('"').ok_or_else(unterminated)?;
            Ok(decode(&body, "\\'\"abfnrtv"))
        }
        None | Some('\n') => Ok(String::new()),
        Some(_) => Ok(unquoted(reader)),
    }
}

fn key(reader: &mut Reader, line: usize) -> Result<Option<String>> {
    let bad = || Error::new(format!("line {line}: cannot read a name"));
    match reader.peek() {
        Some('#') => Ok(None),
        Some('\'') => {
            reader.bump();
            let name = reader.take_while(|c| c != '\'');
            if name.is_empty() || reader.bump() != Some('\'') {
                return Err(bad());
            }
            Ok(Some(name))
        }
        _ => {
            let name = reader.take_while(|c| c != '=' && c != '#' && !space(c));
            if name.is_empty() {
                return Err(bad());
            }
            Ok(Some(name))
        }
    }
}

// Every name in the file with its value, in file order. A name with no `=`
// has no value. The error names the line, never a value.
pub fn parse(text: &str) -> Result<Vec<Entry>> {
    // Python opens the file with universal newlines.
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let variable = regex::Regex::new(VARIABLE).map_err(|e| Error::new(e.to_string()))?;
    let mut reader = Reader {
        chars: text.chars().collect(),
        pos: 0,
        line: 1,
    };
    let mut entries = Vec::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    loop {
        reader.skip_while(space);
        if reader.peek().is_none() {
            break;
        }
        let line = reader.line;
        let export = "export"
            .chars()
            .enumerate()
            .all(|(i, c)| reader.at(i) == Some(c))
            && reader.at(6).is_some_and(inline_space);
        if export {
            reader.pos += 6;
            reader.skip_while(inline_space);
        }
        let name = key(&mut reader, line)?;
        reader.skip_while(inline_space);
        let value = if reader.peek() == Some('=') {
            reader.bump();
            reader.skip_while(inline_space);
            Some(value(&mut reader, line)?)
        } else {
            None
        };
        reader.skip_while(inline_space);
        if reader.peek() == Some('#') {
            reader.skip_while(|c| c != '\n');
        }
        reader.skip_while(inline_space);
        match reader.bump() {
            None | Some('\n') => {}
            Some(_) => {
                return Err(Error::new(format!(
                    "line {line}: text after the value, quote the whole value"
                )));
            }
        }
        let Some(name) = name else { continue };
        check_name(&name).map_err(|_| {
            Error::new(format!("line {line}: a name must match ^[A-Z_][A-Z0-9_]*$"))
        })?;
        if let Some(first) = seen.insert(name.clone(), line) {
            return Err(Error::new(format!(
                "line {line}: {name} is also on line {first}, python-dotenv would keep only the last"
            )));
        }
        if value.as_deref().is_some_and(|v| variable.is_match(v)) {
            return Err(Error::new(format!(
                "line {line}: the value of {name} holds ${{...}}, which python-dotenv would expand"
            )));
        }
        entries.push(Entry { name, value });
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::parse;

    fn refusal(text: &str) -> String {
        match parse(text) {
            Ok(_) => panic!("parsed: {text:?}"),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn each_refusal_names_its_cause_and_line() {
        let cases = [
            (
                "ALPHA_ONE=one\nALPHA_REF='a-${HOME}-b'\n",
                "line 2: the value of ALPHA_REF holds",
            ),
            (
                "ALPHA_ONE=one\n\nALPHA_ONE=two\n",
                "line 3: ALPHA_ONE is also on line 1",
            ),
            (
                "ALPHA_ONE=one\nALPHA_OPEN=\"never closed\n",
                "line 2: a quoted value has no closing quote",
            ),
            (
                "ALPHA_ONE=\"one\" trailing\n",
                "line 1: text after the value",
            ),
            (
                "ALPHA_ONE=one\nalpha_lower=one\n",
                "line 2: a name must match",
            ),
            (
                "ALPHA_ONE=one\nsecond-line-of-a-value\n",
                "line 2: a name must match",
            ),
        ];
        for (text, expected) in cases {
            let said = refusal(text);
            assert!(said.contains(expected), "{text:?}: {said}");
            assert!(
                !said.contains("never closed")
                    && !said.contains("a-$")
                    && !said.contains("second-line")
                    && !said.contains("alpha_lower"),
                "{said}"
            );
        }
    }

    #[test]
    fn a_dollar_with_no_braces_stays_as_it_is() {
        let entries = parse("ALPHA_ONE=$HOME ${A:B} ${\n").unwrap();
        assert_eq!(entries[0].value.as_deref(), Some("$HOME ${A:B} ${"));
    }
}
