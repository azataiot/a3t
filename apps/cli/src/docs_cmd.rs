use ag_core::docs::Scope;
use ag_core::{Home, Project, Result, sync};
use clap::Subcommand;
use std::path::Path;

#[derive(Subcommand)]
pub enum CommentAction {
    /// Add a comment, on the words it quotes (with an ag server)
    Add {
        text: String,
        /// The words of the doc that the comment is about
        #[arg(long, default_value = "")]
        quote: String,
    },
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
    /// Print a doc's text, and its revision on stderr for `ag docs put --base`
    Get {
        doc: String,
        #[arg(long, conflicts_with = "project")]
        user: bool,
        #[arg(long)]
        project: Option<String>,
    },
    /// Write a doc's whole text from a file, or from stdin with `-`
    Put {
        doc: String,
        file: std::path::PathBuf,
        #[arg(long, conflicts_with = "project")]
        user: bool,
        #[arg(long)]
        project: Option<String>,
        /// The revision you read, or `new` for a doc that must not exist yet
        #[arg(long)]
        base: Option<String>,
    },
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
    let flag = flag(user, named.as_deref());
    if done {
        let author = format!("agent@{}", home.settings()?.machine);
        let by = detected_agent();
        let round = ag_core::review::done(home, scope, &doc, &author, by.as_ref())?;
        let mut lines = vec![format!("answered round {round}")];
        lines.extend(sync::sync(home)?);
        return Ok(lines);
    }
    record_handoff(home, scope, &doc, cwd, named.as_deref());
    use ag_core::review::{Outcome, wait};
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
            round_lines(&flag, &doc, &round, &threads, &questions)
        }
        Outcome::Ended(status) => ended_lines(&doc, &status),
        Outcome::TimedOut => timed_out_lines(&doc),
    };
    Ok(lines)
}

// How a doc command names the doc's scope again, for the next command.
pub(crate) fn action_name(action: &DocsAction) -> &'static str {
    match action {
        DocsAction::Check { .. } => "check",
        DocsAction::Fold => "fold",
        DocsAction::Get { .. } => "get",
        DocsAction::Put { .. } => "put",
    }
}

pub(crate) fn flag(user: bool, named: Option<&str>) -> String {
    match named {
        _ if user => " --user".to_string(),
        Some(p) => format!(" --project {p}"),
        None => String::new(),
    }
}

pub(crate) fn round_lines(
    flag: &str,
    doc: &str,
    round: &ag_core::comments::Round,
    threads: &[ag_core::comments::Thread],
    questions: &[ag_core::comments::QuestionAnswer],
) -> Vec<String> {
    let mut lines = vec![
        format!("round {}", round.id),
        format!("verdict: {}", round.verdict),
    ];
    if !round.note.is_empty() {
        lines.push(format!("note: {}", round.note));
    }
    if round.verdict == "approve" {
        lines.push(format!(
            "next: approved. Run `ag review{flag} {doc} --done` and proceed."
        ));
    } else {
        lines.push(format!(
            "next: answer each comment with `ag comments{flag} {doc} reply <id> --status addressed|done|declined|open \"<text>\"`, then run `ag review{flag} {doc} --done` and `ag review{flag} {doc}` again."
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

pub(crate) fn ended_lines(doc: &str, status: &str) -> Vec<String> {
    vec![format!("ended: status {status}. Stop waiting on {doc}.")]
}

pub(crate) fn timed_out_lines(doc: &str) -> Vec<String> {
    vec![format!("timed out: no Send on {doc}. Stop waiting on it.")]
}

pub(crate) fn comment_lines(
    questions: &[ag_core::comments::QuestionAnswer],
    threads: &[ag_core::comments::Thread],
) -> Vec<String> {
    let mut out: Vec<String> = questions.iter().map(question_text).collect();
    out.extend(threads.iter().map(thread_text));
    out
}

pub fn brief(home: &Home, address: &str) -> Result<Vec<String>> {
    let brief = ag_core::brief::brief(home, address)?;
    for warning in &brief.warnings {
        eprintln!("a3t: {warning}");
    }
    Ok(brief.lines)
}

pub fn docs(home: &Home, cwd: &Path, action: DocsAction) -> Result<Vec<String>> {
    match action {
        DocsAction::Check { doc, user, project } => {
            use ag_core::docs;
            let project = doc_project(cwd, user, project.as_deref())?;
            let scope = project.as_deref().map_or(Scope::User, Scope::Project);
            let found = docs::find(home, scope, &doc)?;
            let parsed = docs::document_questions(&docs::read(&found)?);
            if !parsed.errors.is_empty() {
                return Err(ag_core::Error::new(parsed.errors.join("\n")));
            }
            Ok(vec![format!(
                "{doc}: {} questions checked",
                parsed.blocks.len()
            )])
        }
        DocsAction::Fold => ag_core::docs::fold(home),
        DocsAction::Get { doc, user, project } => {
            use ag_core::docs;
            let project = doc_project(cwd, user, project.as_deref())?;
            let scope = project.as_deref().map_or(Scope::User, Scope::Project);
            let text = docs::read(&docs::find(home, scope, &doc)?)?;
            eprintln!("revision: {}", docs::revision(&text));
            print!("{text}");
            Ok(Vec::new())
        }
        DocsAction::Put {
            doc,
            file,
            user,
            project,
            base,
        } => {
            use ag_core::docs;
            let project = doc_project(cwd, user, project.as_deref())?;
            let scope = project.as_deref().map_or(Scope::User, Scope::Project);
            let text = read_input(&file)?;
            let base = match base.as_deref() {
                None => docs::Base::Any,
                Some("new") => docs::Base::New,
                Some(revision) => docs::Base::Revision(revision),
            };
            let put = docs::put(home, scope, &doc, &text, base)?;
            let mut lines = vec![written_line(&doc, put.created, put.changed, &put.revision)];
            if put.changed {
                lines.extend(sync::sync(home)?);
            }
            Ok(lines)
        }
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
    let filter = ag_core::search::Filter {
        kind,
        disposition,
        all,
        ..Default::default()
    };
    let hits = ag_core::search::search(home, &words.join(" "), limit, &filter)?;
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
    Ok(vec![ag_core::docs::url(home, scope, doc)?])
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
    let found = ag_core::docs::find(home, scope, doc)?;
    let path = found.comments_dir();
    match action {
        None => {
            let loaded = ag_core::comments::load(&path)?;
            for bad in &loaded.unreadable {
                eprintln!("a3t: cannot read {bad}");
            }
            Ok(comment_lines(&loaded.questions, &loaded.threads))
        }
        Some(CommentAction::Add { .. }) => Err(ag_core::Error::invalid(
            "`ag comments add` needs an ag server: comment on the doc's page instead",
        )),
        Some(CommentAction::Reply { id, status, text }) => {
            let author = format!("agent@{}", home.settings()?.machine);
            let by = detected_agent();
            ag_core::comments::reply(&path, &id, &author, by.as_ref(), &status, &text)?;
            Ok(vec![format!("replied to {id} ({status})")])
        }
    }
}

fn question_text(q: &ag_core::comments::QuestionAnswer) -> String {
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

fn thread_text(t: &ag_core::comments::Thread) -> String {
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

fn detected_agent() -> Option<ag_core::agent::Detected> {
    let found = ag_core::agent::from_env();
    if let Some(warning) = &found.warning {
        eprintln!("a3t: {warning}");
    }
    found.agent
}

// A file's text, or stdin's with `-`.
pub(crate) fn read_input(file: &Path) -> Result<String> {
    if file == Path::new("-") {
        let mut text = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)?;
        return Ok(text);
    }
    std::fs::read_to_string(file).map_err(|e| ag_core::Error::io(file, e))
}

pub(crate) fn written_line(doc: &str, created: bool, changed: bool, revision: &str) -> String {
    let what = match (created, changed) {
        (true, _) => "created",
        (false, true) => "wrote",
        (false, false) => "no change to",
    };
    format!("{what} {doc} (revision {revision})")
}

// The project of a doc command: none with --user, the named one with
// --project, else the one of the current folder.
pub(crate) fn doc_project(cwd: &Path, user: bool, named: Option<&str>) -> Result<Option<String>> {
    match (user, named) {
        (true, _) => Ok(None),
        (false, Some(name)) => {
            ag_core::docs::check_part(name)?;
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
    let Ok(found) = ag_core::docs::find(home, scope, doc) else {
        return;
    };
    let here = Project::find_optional(cwd).ok().flatten();
    let here_name = here.as_ref().map(|p| p.name.clone());
    let (project, checkout) = match named {
        None => (here_name, true),
        Some(_) => {
            let (stored, _) = ag_core::docs::stored_names(home, &found);
            let same = here_name.is_some() && here_name == stored;
            (stored, same)
        }
    };
    let by = detected_agent();
    if let Err(e) = ag_core::provenance::record(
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
