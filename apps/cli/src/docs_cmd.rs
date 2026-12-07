use a3t_core::docs::Scope;
use a3t_core::{Home, Project, Result, sync};
use clap::Subcommand;
use std::path::Path;

#[derive(Subcommand)]
pub enum CommentAction {
    /// Answer a comment and set its status
    Reply {
        id: String,
        #[arg(long)]
        status: String,
        text: String,
    },
}

#[derive(Subcommand)]
pub enum DocsAction {
    /// Validate typed questions in a document
    Check {
        doc: String,
        #[arg(long, conflicts_with = "project")]
        user: bool,
        #[arg(long)]
        project: Option<String>,
    },
    /// Make each flat doc `<name>.md` a folder `<name>/index.md`, with its comments and records
    Fold,
}

pub struct ReviewRequest {
    pub doc: String,
    pub user: bool,
    pub project: Option<String>,
    pub done: bool,
    pub poll: u64,
    pub timeout: u64,
}

pub fn review(home: &Home, cwd: &Path, req: ReviewRequest) -> Result<Vec<String>> {
    let ReviewRequest {
        doc,
        user,
        project: named,
        done,
        poll,
        timeout,
    } = req;
    let project = doc_project(cwd, user, named.as_deref())?;
    let scope = project.as_deref().map_or(Scope::User, Scope::Project);
    let flag = match &named {
        _ if user => " --user".to_string(),
        Some(p) => format!(" --project {p}"),
        None => String::new(),
    };
    if done {
        let author = format!("agent@{}", home.settings()?.machine);
        let by = detected_agent();
        let round = a3t_core::review::done(home, scope, &doc, &author, by.as_ref())?;
        let mut lines = vec![format!("answered round {round}")];
        lines.extend(sync::sync(home)?);
        return Ok(lines);
    }
    record_handoff(home, scope, &doc, cwd, named.as_deref());
    use a3t_core::review::{Outcome, wait};
    let outcome = wait(
        home,
        scope,
        &doc,
        std::time::Duration::from_secs(poll),
        std::time::Duration::from_secs(timeout),
        |e| eprintln!("a3t: sync while waiting failed: {e}"),
    )?;
    let lines = match outcome {
        Outcome::Round {
            round,
            threads,
            questions,
            warnings,
        } => {
            for warning in &warnings {
                eprintln!("a3t: cannot read {warning}");
            }
            let mut lines = vec![
                format!("round {}", round.id),
                format!("verdict: {}", round.verdict),
            ];
            if !round.note.is_empty() {
                lines.push(format!("note: {}", round.note));
            }
            if round.verdict == "approve" {
                lines.push(format!(
                    "next: approved. Run `az review{flag} {doc} --done` and proceed."
                ));
            } else {
                lines.push(format!(
                    "next: answer each comment with `az comments{flag} {doc} reply <id> --status addressed|done|declined|open \"<text>\"`, then run `az review{flag} {doc} --done` and `az review{flag} {doc}` again."
                ));
            }
            if !questions.is_empty() {
                lines.push(String::new());
                lines.extend(questions.iter().map(question_text));
            }
            if !threads.is_empty() {
                lines.push(String::new());
                lines.extend(threads.iter().map(thread_text));
            }
            lines
        }
        Outcome::Ended(status) => {
            vec![format!("ended: status {status}. Stop waiting on {doc}.")]
        }
        Outcome::TimedOut => {
            vec![format!("timed out: no Send on {doc}. Stop waiting on it.")]
        }
    };
    Ok(lines)
}

pub fn brief(home: &Home, address: &str) -> Result<Vec<String>> {
    let brief = a3t_core::brief::brief(home, address)?;
    for warning in &brief.warnings {
        eprintln!("a3t: {warning}");
    }
    Ok(brief.lines)
}

pub fn docs(home: &Home, cwd: &Path, action: DocsAction) -> Result<Vec<String>> {
    match action {
        DocsAction::Check { doc, user, project } => {
            use a3t_core::docs;
            let project = doc_project(cwd, user, project.as_deref())?;
            let scope = project.as_deref().map_or(Scope::User, Scope::Project);
            let found = docs::find(home, scope, &doc)?;
            let parsed = docs::document_questions(&docs::read(&found)?);
            if !parsed.errors.is_empty() {
                return Err(a3t_core::Error::new(parsed.errors.join("\n")));
            }
            Ok(vec![format!(
                "{doc}: {} questions checked",
                parsed.blocks.len()
            )])
        }
        DocsAction::Fold => a3t_core::docs::fold(home),
    }
}

pub fn search(
    home: &Home,
    words: Vec<String>,
    limit: usize,
    kind: Option<String>,
    disposition: Option<String>,
    all: bool,
) -> Result<Vec<String>> {
    let filter = a3t_core::search::Filter {
        kind,
        disposition,
        all,
    };
    let hits = a3t_core::search::search(home, &words.join(" "), limit, &filter)?;
    if hits.is_empty() {
        Ok(vec!["No matches".to_string()])
    } else {
        Ok(hits
            .iter()
            .flat_map(|h| {
                let snippet: String = h.snippet.iter().map(|s| s.text.as_str()).collect();
                let label = match h.disposition.as_str() {
                    "" => String::new(),
                    d => format!("  [{d}]"),
                };
                [
                    format!("{}  {}{label}", h.place(), h.title),
                    format!("  {}", snippet.replace('\n', " ")),
                ]
            })
            .collect())
    }
}

pub fn url(
    home: &Home,
    cwd: &Path,
    doc: &str,
    user: bool,
    project: Option<String>,
) -> Result<Vec<String>> {
    let project = doc_project(cwd, user, project.as_deref())?;
    let scope = project.as_deref().map_or(Scope::User, Scope::Project);
    Ok(vec![a3t_core::docs::url(home, scope, doc)?])
}

pub fn comments(
    home: &Home,
    cwd: &Path,
    doc: &str,
    user: bool,
    project: Option<String>,
    action: Option<CommentAction>,
) -> Result<Vec<String>> {
    let project = doc_project(cwd, user, project.as_deref())?;
    let scope = project.as_deref().map_or(Scope::User, Scope::Project);
    let found = a3t_core::docs::find(home, scope, doc)?;
    let path = found.comments_dir();
    match action {
        None => {
            let loaded = a3t_core::comments::load(&path)?;
            for bad in &loaded.unreadable {
                eprintln!("a3t: cannot read {bad}");
            }
            let mut out: Vec<String> = loaded.questions.iter().map(question_text).collect();
            out.extend(loaded.threads.iter().map(thread_text));
            Ok(out)
        }
        Some(CommentAction::Reply { id, status, text }) => {
            let author = format!("agent@{}", home.settings()?.machine);
            let by = detected_agent();
            a3t_core::comments::reply(&path, &id, &author, by.as_ref(), &status, &text)?;
            Ok(vec![format!("replied to {id} ({status})")])
        }
    }
}

fn question_text(q: &a3t_core::comments::QuestionAnswer) -> String {
    let mut parts = Vec::new();
    if !q.choices.is_empty() {
        parts.push(q.choices.join(", "));
    }
    if !q.note.is_empty() {
        parts.push(format!("note: {}", q.note));
    }
    format!(
        "question {} [{}]: {}",
        q.question,
        q.author,
        parts.join(" · ")
    )
}

fn thread_text(t: &a3t_core::comments::Thread) -> String {
    let context = match &t.ui_target {
        Some(target) => {
            let mut line = format!("  UI: {} on {}", target.label, target.page());
            for value in [&target.key, &target.item] {
                if !value.is_empty() {
                    line.push_str(&format!(" [{value}]"));
                }
            }
            line
        }
        None => format!("  > {}", t.quote),
    };
    let replies: String = t
        .replies
        .iter()
        .map(|r| {
            let agent = r
                .agent
                .as_deref()
                .map(|a| format!(" ({a})"))
                .unwrap_or_default();
            format!("\n    {}{agent} ({}): {}", r.author, r.status, r.body)
        })
        .collect();
    let intent = match t.intent.as_deref() {
        Some("delete") => " [suggest-delete]",
        _ => "",
    };
    format!(
        "{} [{}]{intent} {}\n{context}\n  {}{replies}",
        t.id, t.status, t.author, t.body
    )
}

fn detected_agent() -> Option<a3t_core::agent::Detected> {
    let found = a3t_core::agent::from_env();
    if let Some(warning) = &found.warning {
        eprintln!("a3t: {warning}");
    }
    found.agent
}

// The project of a doc command: none with --user, the named one with
// --project, else the one of the current folder.
fn doc_project(cwd: &Path, user: bool, named: Option<&str>) -> Result<Option<String>> {
    match (user, named) {
        (true, _) => Ok(None),
        (false, Some(name)) => {
            a3t_core::docs::check_part(name)?;
            Ok(Some(name.to_string()))
        }
        (false, None) => Ok(Some(Project::find(cwd)?.name)),
    }
}

// A hand-off with no record is a state the web view shows, so a failed
// write never stops the wait. A doc that is not there yet is left to the
// wait, which knows when that is fine. With --project the record names the
// doc project, and the checkout only when the current folder belongs to it.
fn record_handoff(home: &Home, scope: Scope, doc: &str, cwd: &Path, named: Option<&str>) {
    let Ok(found) = a3t_core::docs::find(home, scope, doc) else {
        return;
    };
    let here = Project::find_optional(cwd).ok().flatten();
    let here_name = here.as_ref().map(|p| p.name.clone());
    let (project, checkout) = match named {
        None => (here_name, true),
        Some(_) => {
            let (stored, _) = a3t_core::docs::stored_names(home, &found);
            let same = here_name.is_some() && here_name == stored;
            (stored, same)
        }
    };
    let by = detected_agent();
    if let Err(e) = a3t_core::provenance::record(
        home,
        &found,
        checkout.then_some(cwd),
        project.as_deref(),
        here.as_ref().map(|p| p.root.as_path()),
        by.as_ref(),
    ) {
        eprintln!("a3t: cannot record the hand-off of {doc}: {e}");
    }
}
