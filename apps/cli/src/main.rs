mod assets;
mod secrets_cmd;
mod serve;
mod view;

use a3t_core::docs::{Listed, Scope};
use a3t_core::{
    Home, Project, config, datasets, doctor, hook, hooks_install, init, memory, pages,
    permissions_install, rules, setup, sheets, skills, sync, update, user_settings,
    user_settings::UserSettings, worktree_include,
};
use clap::{Parser, Subcommand};
use secrets_cmd::{KeyAction, Outcome, SecretsAction};
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "az",
    version,
    about = "a3t: docs, sheets, pages, memory, skills and secrets for your coding agents"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Clone the store and the vault into ~/.a3t on this machine
    Setup {
        #[arg(long)]
        store_remote: Option<String>,
        #[arg(long)]
        vault_remote: Option<String>,
        #[arg(long, help = "Set up without the vault, for a web host")]
        no_vault: bool,
        #[arg(
            long,
            help = "The address of the web view, such as https://a3t.example"
        )]
        web_url: Option<String>,
        #[arg(
            long,
            help = "The address of the web view for this machine only, when it differs"
        )]
        web_url_here: Option<String>,
        #[arg(long, help = "Your name on the comments you write in the web view")]
        owner: Option<String>,
        #[arg(long, help = "The address of your Xet hub, for `az data`")]
        hub_endpoint: Option<String>,
        #[arg(long, help = "Your namespace on the hub")]
        hub_namespace: Option<String>,
        #[arg(long, help = "The name of the global secret that holds the hub token")]
        hub_token: Option<String>,
        #[arg(
            long,
            help = "Make git read your global ignore from user/gitignore in the store"
        )]
        global_gitignore: bool,
        #[arg(
            long,
            requires = "global_gitignore",
            help = "Lose the ignore rules of this machine that the store file lacks"
        )]
        drop: bool,
    },
    /// Wait for the owner's Send on a doc, or answer the round with --done
    Review {
        doc: String,
        #[arg(long)]
        user: bool,
        #[arg(
            long,
            conflicts_with = "user",
            help = "The project of the doc, from any folder"
        )]
        project: Option<String>,
        #[arg(long, help = "Mark the open round answered, then sync")]
        done: bool,
        #[arg(long, default_value_t = 30, help = "Seconds between pulls")]
        poll: u64,
        #[arg(long, default_value_t = 86_400, help = "Seconds to wait in all")]
        timeout: u64,
    },
    /// Print what an agent needs to join the work on a doc or a sheet
    Brief {
        /// The web path or the full address of the doc or the sheet
        address: String,
    },
    /// Search every doc, in all projects and your own
    Search {
        #[arg(required = true)]
        words: Vec<String>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// Only docs with this `type:`
        #[arg(long = "type", value_name = "TYPE")]
        kind: Option<String>,
        /// Only docs with this `disposition:`, finished ones too
        #[arg(long)]
        disposition: Option<String>,
        /// Also show finished docs: done, final, declined, superseded or archived
        #[arg(long)]
        all: bool,
    },
    /// Print the web address of a doc
    Url {
        doc: String,
        #[arg(long)]
        user: bool,
        #[arg(
            long,
            conflicts_with = "user",
            help = "The project of the doc, from any folder"
        )]
        project: Option<String>,
    },
    /// Link this repo to its project folder as ./a3t
    Init,
    /// Read project settings from az.toml
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Print this project's folder, or with --user the folder for docs that span projects
    Path {
        #[arg(long)]
        user: bool,
    },
    /// Commit a3t's own changes, pull with rebase and push, for the store and the vault
    Sync,
    /// Report the clones, their remotes and this repo's link
    Doctor,
    /// This machine's keys
    Key {
        #[command(subcommand)]
        action: KeyAction,
    },
    /// Secrets: set, list, run, history, use, delete, rotate
    Secrets {
        #[command(subcommand)]
        action: SecretsAction,
    },
    /// Install the latest release of az, or the release of a tag
    Update {
        #[arg(help = "A release tag such as v0.2.0, also an older one")]
        tag: Option<String>,
        #[arg(
            long,
            conflicts_with = "tag",
            help = "Print the installed and the latest version, change nothing"
        )]
        check: bool,
    },
    /// Agent hook: refuse a tool call that names an a3t key or a decrypted secret
    Guard,
    /// Agent hooks for a repo whose az.toml says store = "a3t"
    Hook {
        #[command(subcommand)]
        event: HookEvent,
    },
    /// Agent hook entries: write them into an agent's settings
    Hooks {
        #[command(subcommand)]
        action: HooksAction,
    },
    /// The global rules file: link it to the place each agent reads
    Rules {
        #[command(subcommand)]
        action: RulesAction,
    },
    /// Serve the store as web pages: docs, comments, sheets, pages
    Serve {
        /// Address to listen on
        #[arg(long, default_value = "127.0.0.1:3410")]
        listen: String,
        /// A host name the server answers, such as a3t.example. Repeat for more
        #[arg(long = "allow-host")]
        allow_hosts: Vec<String>,
        /// Optional separate host name dedicated to /pages/ so full JS pages run on their own origin
        #[arg(long = "pages-host")]
        pages_host: Option<String>,
    },
    /// Sheets: tables with tabs, one CSV file per tab
    Sheets {
        #[command(subcommand)]
        action: SheetsAction,
    },
    /// HTML pages, served by the web view with their assets
    Pages {
        #[command(subcommand)]
        action: PagesAction,
    },
    /// Project datasets on the Xet hub: add, push, pull, list
    Data {
        #[command(subcommand)]
        action: DataAction,
    },
    /// Agent memory: link it into the store, list it, read it
    Memory {
        #[command(subcommand)]
        action: MemoryAction,
    },
    /// Skills: the hub and this project's skills
    Skills {
        #[command(subcommand)]
        action: SkillsAction,
    },
    /// Documents: check questions or fold flat documents into folders
    Docs {
        #[command(subcommand)]
        action: DocsAction,
    },
    /// Read a doc's comments, or answer one
    Comments {
        /// The doc name in this project's docs folder
        doc: String,
        /// The doc is in the user scope, not in this project
        #[arg(long)]
        user: bool,
        #[arg(
            long,
            conflicts_with = "user",
            help = "The project of the doc, from any folder"
        )]
        project: Option<String>,
        #[command(subcommand)]
        action: Option<CommentAction>,
    },
}

#[derive(Subcommand)]
enum HookEvent {
    /// Link the project, its rules and its skills, then sync
    SessionStart {
        /// Ask the Claude desktop app to grant the store folder
        #[arg(long)]
        file_pane_hint: bool,
    },
    /// Sync, at most once in five minutes
    Stop,
}

#[derive(Subcommand)]
enum RulesAction {
    /// Link user/AGENTS.md for one agent: claude, codex, agy or grok
    Install {
        agent: Option<String>,
        /// Every agent
        #[arg(long)]
        all: bool,
    },
}

#[derive(Subcommand)]
enum HooksAction {
    /// Add the a3t entries for one agent: claude, codex, agy or grok
    Install {
        agent: Option<String>,
        /// Every agent
        #[arg(long)]
        all: bool,
        /// Also the permission rules for the store and az
        #[arg(long)]
        permissions: bool,
        /// Also the link to the global rules file, as `az rules install`
        #[arg(long)]
        rules: bool,
    },
}

#[derive(Subcommand)]
enum CommentAction {
    /// Answer a comment and set its status
    Reply {
        id: String,
        #[arg(long)]
        status: String,
        text: String,
    },
}

#[derive(Subcommand)]
enum SheetsAction {
    /// Write one tab from a CSV file, and add the tab to the sheet
    Set {
        name: String,
        #[arg(long)]
        tab: String,
        file: std::path::PathBuf,
    },
    /// Sheet names and their tabs, in order
    List,
    /// Print one tab as CSV
    Get {
        name: String,
        #[arg(long)]
        tab: String,
    },
}

#[derive(clap::Args)]
struct KeepArgs {
    /// An existing path that holds the copy kept off the hub
    #[arg(long)]
    keep: Option<std::path::PathBuf>,
    /// Where the kept copy is, when it is not a path on this machine
    #[arg(long)]
    keep_note: Option<String>,
    /// Record a --keep copy in another form, such as an archive. Needs --keep-note
    #[arg(long)]
    keep_any: bool,
}

#[derive(Subcommand)]
enum DataAction {
    /// Upload a folder or file and pin the new revision
    Push {
        name: String,
        path: std::path::PathBuf,
        /// dataset or model, for a new repo. An existing one keeps its kind
        #[arg(long)]
        kind: Option<String>,
        #[command(flatten)]
        keep: KeepArgs,
    },
    /// Record a repo that is already on the hub
    Add {
        name: String,
        repo: String,
        #[arg(long, default_value = "dataset")]
        kind: String,
        #[arg(long)]
        revision: Option<String>,
        #[command(flatten)]
        keep: KeepArgs,
    },
    /// Download the pinned revision, by default into ./data/NAME
    Pull {
        name: String,
        #[arg(long)]
        to: Option<std::path::PathBuf>,
    },
    /// Datasets of this project and the state of their kept copies
    List,
}

#[derive(Subcommand)]
enum MemoryAction {
    /// Give an agent's memory folder a home in the store: claude, codex or grok
    Link {
        agent: String,
        /// Also take over a folder that links somewhere else
        #[arg(long)]
        adopt_link: bool,
    },
    /// Agent memory folders in the store
    List,
    /// Print an agent's markdown notes
    Show {
        agent: String,
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        machine: Option<String>,
    },
    /// Copy a machine's notes from the store into an empty agent folder
    Restore {
        agent: String,
        /// The machine whose notes to copy
        #[arg(long)]
        machine: String,
    },
}

#[derive(Subcommand)]
enum SkillsAction {
    /// Hub skills and this project's skills
    List,
    /// Link this project's skills into the repo for every agent
    Link,
    /// Link the hub skills for one agent: claude, codex, agy or grok
    Install {
        agent: Option<String>,
        /// Every agent
        #[arg(long)]
        all: bool,
    },
}

#[derive(Subcommand)]
enum PagesAction {
    /// Copy an HTML file, or a folder with index.html, into the project's pages
    Add {
        name: String,
        path: std::path::PathBuf,
    },
    /// Page names and sizes
    List,
}

#[derive(Subcommand)]
enum DocsAction {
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

#[derive(Subcommand)]
enum ConfigAction {
    /// Print a [workflow] value with its default applied
    Get { key: String },
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(Outcome { lines, code }) => {
            for line in lines {
                println!("{line}");
            }
            ExitCode::from(u8::try_from(code).unwrap_or(1))
        }
        Err(e) => {
            eprintln!("a3t: {e}");
            ExitCode::FAILURE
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
fn doc_project(
    cwd: &std::path::Path,
    user: bool,
    named: Option<&str>,
) -> a3t_core::Result<Option<String>> {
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
fn record_handoff(
    home: &Home,
    scope: Scope,
    doc: &str,
    cwd: &std::path::Path,
    named: Option<&str>,
) {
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

fn warned<T>(listing: Listed<T>) -> Vec<T> {
    for bad in &listing.unreadable {
        eprintln!("a3t: cannot read {bad}");
    }
    listing.items
}

// A hook must never fail a session, so every problem is a line and the exit
// code stays 0.
fn run_hook(event: &HookEvent) -> Outcome {
    let located = Home::locate().and_then(|home| {
        let start = std::env::current_dir()?;
        Ok((home, hook::session_folder(&hook_input(), start)))
    });
    let lines = match (located, event) {
        (Err(e), _) => vec![format!("a3t: {e}")],
        (Ok((home, cwd)), HookEvent::SessionStart { file_pane_hint }) => {
            hook::session_start(&home, &cwd, *file_pane_hint)
        }
        (Ok((home, cwd)), HookEvent::Stop) => hook::stop(&home, &cwd),
    };
    Outcome { lines, code: 0 }
}

// An agent closes the input after it writes it. A pipe that stays open must
// not hold the session, so the read gives up after a short wait.
fn hook_input() -> Vec<u8> {
    use std::io::{IsTerminal, Read};
    if std::io::stdin().is_terminal() {
        return Vec::new();
    }
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut input = Vec::new();
        let _ = std::io::stdin().read_to_end(&mut input);
        let _ = send.send(input);
    });
    receive
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap_or_default()
}

fn run(cli: Cli) -> a3t_core::Result<Outcome> {
    if let Command::Guard = cli.command {
        return secrets_cmd::guard();
    }
    if let Command::Hook { event } = &cli.command {
        return Ok(run_hook(event));
    }
    if let Command::Update { tag, check } = &cli.command {
        return Ok(update::update(tag.as_deref(), *check)?.into());
    }
    let home = Home::locate()?;
    let cwd = std::env::current_dir()?;
    let lines = match cli.command {
        Command::Setup {
            store_remote,
            vault_remote,
            no_vault,
            web_url,
            web_url_here,
            owner,
            hub_endpoint,
            hub_namespace,
            hub_token,
            global_gitignore,
            drop,
        } => {
            let remotes = setup::remotes(&home, store_remote, vault_remote, no_vault)?;
            let global_ignore = if global_gitignore {
                setup::GlobalIgnore::FromStore { drop }
            } else {
                setup::GlobalIgnore::Keep
            };
            let mut lines = setup::setup(
                &home,
                &remotes,
                setup::WebUrl {
                    shared: web_url.as_deref(),
                    here: web_url_here.as_deref(),
                },
                global_ignore,
            )?;
            let written = UserSettings::update(user_settings::Update {
                owner,
                hub_endpoint,
                hub_namespace,
                hub_token,
            })?;
            if let Some(path) = written {
                lines.push(format!("{} written", path.display()));
            }
            lines
        }
        Command::Init => {
            let project = Project::find(&cwd)?;
            let dir = init::init(&home, &project)?;
            let mut lines = vec![format!("./{} -> {}", init::LINK_NAME, dir.display())];
            // A refused rules link does not hold back the other link.
            let rules_linked = rules::link(&home, &project);
            let include_linked = worktree_include::link(&home, &project);
            if rules_linked? {
                lines.push(format!(
                    "./{} -> {}",
                    rules::FILE,
                    rules::target().display()
                ));
            }
            if include_linked? {
                lines.push(format!(
                    "./{} -> {}",
                    worktree_include::LINK.link_name,
                    worktree_include::LINK.target().display()
                ));
            }
            lines
        }
        Command::Config {
            action: ConfigAction::Get { key },
        } => {
            let project = Project::find(&cwd)?;
            vec![config::get(&project, &key)?]
        }
        Command::Path { user: true } => vec![home.user().display().to_string()],
        Command::Path { user: false } => {
            let project = Project::find(&cwd)?;
            vec![home.project(&project.name).display().to_string()]
        }
        Command::Review {
            doc,
            user,
            project,
            done,
            poll,
            timeout,
        } => {
            let named = project;
            let project = doc_project(&cwd, user, named.as_deref())?;
            let scope = project.as_deref().map_or(Scope::User, Scope::Project);
            let flag = match &named {
                _ if user => " --user".to_string(),
                Some(p) => format!(" --project {p}"),
                None => String::new(),
            };
            if done {
                let author = format!("agent@{}", home.settings()?.machine);
                let by = detected_agent();
                let round = a3t_core::review::done(&home, scope, &doc, &author, by.as_ref())?;
                let mut lines = vec![format!("answered round {round}")];
                lines.extend(sync::sync(&home)?);
                return Ok(lines.into());
            }
            record_handoff(&home, scope, &doc, &cwd, named.as_deref());
            use a3t_core::review::{Outcome, wait};
            let outcome = wait(
                &home,
                scope,
                &doc,
                std::time::Duration::from_secs(poll),
                std::time::Duration::from_secs(timeout),
                |e| eprintln!("a3t: sync while waiting failed: {e}"),
            )?;
            match outcome {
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
            }
        }
        Command::Brief { address } => {
            let brief = a3t_core::brief::brief(&home, &address)?;
            for warning in &brief.warnings {
                eprintln!("a3t: {warning}");
            }
            brief.lines
        }
        Command::Docs {
            action: DocsAction::Check { doc, user, project },
        } => {
            use a3t_core::docs;
            let project = doc_project(&cwd, user, project.as_deref())?;
            let scope = project.as_deref().map_or(Scope::User, Scope::Project);
            let found = docs::find(&home, scope, &doc)?;
            let parsed = docs::document_questions(&docs::read(&found)?);
            if !parsed.errors.is_empty() {
                return Err(a3t_core::Error::new(parsed.errors.join("\n")));
            }
            vec![format!("{doc}: {} questions checked", parsed.blocks.len())]
        }
        Command::Docs {
            action: DocsAction::Fold,
        } => a3t_core::docs::fold(&home)?,
        Command::Search {
            words,
            limit,
            kind,
            disposition,
            all,
        } => {
            let filter = a3t_core::search::Filter {
                kind,
                disposition,
                all,
            };
            let hits = a3t_core::search::search(&home, &words.join(" "), limit, &filter)?;
            if hits.is_empty() {
                vec!["No matches".to_string()]
            } else {
                hits.iter()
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
                    .collect()
            }
        }
        Command::Url { doc, user, project } => {
            let project = doc_project(&cwd, user, project.as_deref())?;
            let scope = project.as_deref().map_or(Scope::User, Scope::Project);
            vec![a3t_core::docs::url(&home, scope, &doc)?]
        }
        Command::Sync => sync::sync(&home)?,
        Command::Doctor => doctor::doctor(&home, &cwd),
        Command::Key { action } => return secrets_cmd::key(&home, action),
        Command::Secrets { action } => return secrets_cmd::secrets(&home, &cwd, action),
        Command::Guard | Command::Hook { .. } | Command::Update { .. } => {
            unreachable!("handled above")
        }
        Command::Hooks {
            action:
                HooksAction::Install {
                    agent,
                    all,
                    permissions,
                    rules: link_rules,
                },
        } => {
            let user_home = a3t_core::home::user_home()?;
            let agents = chosen_agents(agent, all)?;
            // Every change is judged before the first write, so a refusal
            // leaves each agent as it was.
            let mut edits = hooks_install::Edits::default();
            let mut lines = Vec::new();
            // The hooks go into the plan first, so they are written before
            // the permission rules.
            for &agent in &agents {
                lines.push(hooks_install::plan(&mut edits, agent, &user_home)?);
                if permissions {
                    lines.push(permissions_install::plan(
                        &mut edits, &home, agent, &user_home,
                    )?);
                }
                if link_rules {
                    rules::check_global(&home, agent, &user_home)?;
                }
            }
            for &agent in agents.iter().filter(|_| link_rules) {
                let target = rules::global_target(agent, &user_home);
                if edits.touches(&target) {
                    return Err(a3t_core::Error::new(format!(
                        "{} is one file with a settings file of this install, so nothing was written",
                        target.display()
                    )));
                }
            }
            edits.write()?;
            if link_rules {
                for &agent in &agents {
                    lines.push(rules::install_global(&home, agent, &user_home)?);
                }
            }
            lines
        }
        Command::Rules {
            action: RulesAction::Install { agent, all },
        } => {
            let user_home = a3t_core::home::user_home()?;
            chosen_agents(agent, all)?
                .into_iter()
                .map(|agent| rules::install_global(&home, agent, &user_home))
                .collect::<a3t_core::Result<Vec<_>>>()?
        }
        Command::Serve {
            listen,
            allow_hosts,
            pages_host,
        } => {
            serve::serve(home, &listen, &allow_hosts, pages_host.as_deref())?;
            vec![]
        }
        Command::Sheets { action } => {
            let project = Project::find(&cwd)?;
            match action {
                SheetsAction::Set { name, tab, file } => {
                    let csv = std::fs::read_to_string(&file)
                        .map_err(|e| a3t_core::Error::new(format!("{}: {e}", file.display())))?;
                    sheets::set(&home, &project.name, &name, &tab, &csv)?;
                    vec![format!("{name}: tab {tab} written")]
                }
                SheetsAction::List => warned(sheets::list(&home, &project.name)?)
                    .into_iter()
                    .map(|s| format!("{}: {}", s.name, s.tabs.join(", ")))
                    .collect(),
                SheetsAction::Get { name, tab } => {
                    let csv = sheets::read_tab(&home, &project.name, &name, &tab)?;
                    std::io::Write::write_all(&mut std::io::stdout(), csv.as_bytes())?;
                    vec![]
                }
            }
        }
        Command::Pages { action } => {
            let project = Project::find(&cwd)?;
            match action {
                PagesAction::Add { name, path } => {
                    pages::add(&home, &project.name, &name, &path)?;
                    vec![format!("{name}: added")]
                }
                PagesAction::List => warned(pages::list(&home, &project.name)?)
                    .into_iter()
                    .map(|p| format!("{} {} bytes", p.name, p.bytes))
                    .collect(),
            }
        }
        Command::Data { action } => {
            let project = Project::find(&cwd)?;
            if let DataAction::List = action {
                let machine = home.settings()?.machine;
                let listing = datasets::list(&home, &project.name)?;
                let unreadable = listing
                    .unreadable
                    .into_iter()
                    .map(|n| format!("{n}  unreadable: fix or remove its file in the store"));
                return Ok(listing
                    .datasets
                    .into_iter()
                    .map(|d| {
                        format!(
                            "{}  {}  {}  {}  {}",
                            d.name,
                            d.repo,
                            &d.revision[..d.revision.len().min(12)],
                            d.pushed_at,
                            datasets::keep_state(&d, &machine).label()
                        )
                    })
                    .chain(unreadable)
                    .collect::<Vec<_>>()
                    .into());
            }
            let access = UserSettings::load()?.hub()?;
            let token_name = access.token_name.clone();
            let globals = secrets_cmd::globals(&project);
            if !globals.contains(&token_name) {
                return Err(a3t_core::Error::new(format!(
                    "this project does not use the hub token. Add it to az.toml:\n[secrets]\nglobal = [\"{token_name}\"]"
                )));
            }
            let token =
                a3t_core::secrets::run::value(&home, &project.name, &globals, &token_name)?
                    .ok_or_else(|| {
                        a3t_core::Error::new(format!(
                            "no {token_name} in the vault: set it with `az secrets set --global {token_name}`"
                        ))
                    })?;
            let hub = datasets::hub(access, token);
            let keep_arg = |k: KeepArgs| datasets::KeepArg {
                path: k.keep,
                note: k.keep_note,
                any: k.keep_any,
            };
            match action {
                DataAction::Push {
                    name,
                    path,
                    kind,
                    keep,
                } => vec![datasets::push(
                    &home,
                    &hub,
                    &project.name,
                    &name,
                    &path,
                    kind.as_deref(),
                    &keep_arg(keep),
                )?],
                DataAction::Add {
                    name,
                    repo,
                    kind,
                    revision,
                    keep,
                } => vec![datasets::add(
                    &home,
                    &hub,
                    &project.name,
                    &name,
                    datasets::HubRepo {
                        repo: &repo,
                        kind: &kind,
                        revision: revision.as_deref(),
                    },
                    &keep_arg(keep),
                )?],
                DataAction::Pull { name, to } => vec![datasets::pull(
                    &home,
                    &hub,
                    &project.name,
                    &project.root,
                    &name,
                    to.as_deref(),
                )?],
                DataAction::List => unreachable!("handled above"),
            }
        }
        Command::Memory { action } => {
            let project = Project::find(&cwd).ok();
            let name = project.as_ref().map(|p| p.name.clone());
            match action {
                MemoryAction::Link { agent, adopt_link } => {
                    let agent = memory::Agent::parse(&agent)?;
                    let root = project.as_ref().map(|p| p.root.clone());
                    vec![memory::link(
                        &home,
                        agent,
                        root.as_deref(),
                        name.as_deref(),
                        adopt_link,
                    )?]
                }
                MemoryAction::List => {
                    let machine = home.settings()?.machine;
                    memory::folders(&home)?
                        .into_iter()
                        .map(|f| {
                            let here =
                                [memory::Agent::Codex, memory::Agent::Grok]
                                    .into_iter()
                                    .any(|a| {
                                        memory::native(a, None).ok().is_some_and(|n| {
                                            std::fs::read_link(n).is_ok_and(|t| t == f.path)
                                        }) || (a == memory::Agent::Codex
                                            && f.label == format!("codex/{machine}")
                                            && memory::copy_registered(&home, a))
                                    });
                            format!(
                                "{}: {} markdown file(s){}",
                                f.label,
                                f.markdown,
                                if here { ", linked here" } else { "" }
                            )
                        })
                        .collect()
                }
                MemoryAction::Show {
                    agent,
                    project,
                    machine,
                } => {
                    let agent = memory::Agent::parse(&agent)?;
                    let project = match agent {
                        memory::Agent::Claude => project.or(name),
                        _ => project,
                    };
                    let text = memory::show(&home, agent, project.as_deref(), machine.as_deref())?;
                    std::io::Write::write_all(&mut std::io::stdout(), text.as_bytes())?;
                    vec![]
                }
                MemoryAction::Restore { agent, machine } => {
                    vec![memory::restore(
                        &home,
                        memory::Agent::parse(&agent)?,
                        &machine,
                    )?]
                }
            }
        }
        Command::Skills {
            action: SkillsAction::Install { agent, all },
        } => {
            let user_home = a3t_core::home::user_home()?;
            skills::install_global(&home, &chosen_agents(agent, all)?, &user_home)?
        }
        Command::Skills { action } => {
            let project = Project::find(&cwd)?;
            match action {
                SkillsAction::List => skills::list(&home, &project.name),
                SkillsAction::Link => skills::link(&home, &project.name, &project.root)?,
                SkillsAction::Install { .. } => unreachable!("handled above"),
            }
        }
        Command::Comments {
            doc,
            user,
            project,
            action,
        } => {
            let project = doc_project(&cwd, user, project.as_deref())?;
            let scope = project.as_deref().map_or(Scope::User, Scope::Project);
            let found = a3t_core::docs::find(&home, scope, &doc)?;
            let path = found.comments_dir();
            match action {
                None => {
                    let loaded = a3t_core::comments::load(&path)?;
                    for bad in &loaded.unreadable {
                        eprintln!("a3t: cannot read {bad}");
                    }
                    let mut out: Vec<String> = loaded.questions.iter().map(question_text).collect();
                    out.extend(loaded.threads.iter().map(thread_text));
                    out
                }
                Some(CommentAction::Reply { id, status, text }) => {
                    let author = format!("agent@{}", home.settings()?.machine);
                    let by = detected_agent();
                    a3t_core::comments::reply(&path, &id, &author, by.as_ref(), &status, &text)?;
                    vec![format!("replied to {id} ({status})")]
                }
            }
        }
    };
    Ok(lines.into())
}

fn chosen_agents(agent: Option<String>, all: bool) -> a3t_core::Result<Vec<hooks_install::Agent>> {
    match (agent, all) {
        (Some(name), false) => Ok(vec![hooks_install::Agent::parse(&name)?]),
        (None, true) => Ok(hooks_install::AGENTS.to_vec()),
        _ => Err(a3t_core::Error::new(
            "name one agent (claude, codex, agy, grok) or pass --all",
        )),
    }
}
