// `ag server`: the data folder of an ag server, its people and their tokens.
// These commands work on the folder itself, on the machine that hosts it.

use crate::secrets_cmd::Outcome;
use ag_core::Result;
use ag_core::server::{self, Server};
use clap::Subcommand;
use std::path::PathBuf;

#[derive(Subcommand)]
pub enum ServerAction {
    /// Make the server's data folder: store folders, database and history
    Init,
    /// Serve the data folder: the web view and the API, for people and agents
    Start {
        /// Address to listen on
        #[arg(long, default_value = "127.0.0.1:3420")]
        listen: String,
        /// A host name the server answers, such as ag.example. Repeat for more
        #[arg(long = "allow-host")]
        allow_hosts: Vec<String>,
        /// Optional separate host name for /pages/, so pages run on their own origin
        #[arg(long = "pages-host")]
        pages_host: Option<String>,
    },
    /// Copy a machine's store and its vault's ciphertext into the server
    Import {
        /// The store to copy (default: A3T_HOME, or ~/.a3t)
        #[arg(long)]
        from: Option<PathBuf>,
        /// Take the store's version of files that differ on the server
        #[arg(long)]
        replace: bool,
    },
    /// People who use this server, each with their own tokens
    Person {
        #[command(subcommand)]
        action: PersonAction,
    },
    /// A person's tokens: add one, list them, revoke one
    Token {
        #[command(subcommand)]
        action: TokenAction,
    },
    /// The agent sessions that have not ended
    Sessions,
    /// The newest writes, with who made each
    Log {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
}

#[derive(Subcommand)]
pub enum PersonAction {
    /// Add a person and print their first token, once
    Add {
        name: String,
        /// A note on the token, such as the machine it is for
        #[arg(long, default_value = "")]
        label: String,
    },
    /// List the people of this server
    List,
    /// Remove a person: their tokens and agent sessions stop working
    Remove { name: String },
}

#[derive(Subcommand)]
pub enum TokenAction {
    /// Make another token for a person and print it, once
    Add {
        person: String,
        #[arg(long, default_value = "")]
        label: String,
    },
    /// List every token, without the tokens themselves
    List,
    /// Revoke a token by the number `token list` shows
    Revoke { id: i64 },
}

pub fn run(data: Option<PathBuf>, action: ServerAction) -> Result<Outcome> {
    let server = Server::locate(data.as_deref())?;
    let lines = match action {
        ServerAction::Init => {
            let made = server.init()?;
            let state = if made { "ready" } else { "already set up" };
            vec![
                format!("{}: {state}", server.root().display()),
                "add a person with `ag server person add <name>`".to_string(),
            ]
        }
        ServerAction::Start {
            listen,
            allow_hosts,
            pages_host,
        } => {
            let home = server.home.clone();
            crate::serve::serve(
                home,
                &listen,
                &allow_hosts,
                pages_host.as_deref(),
                None,
                Some(server),
            )?;
            vec![]
        }
        ServerAction::Import { from, replace } => {
            let from = match from {
                Some(dir) => ag_core::Home {
                    root: std::path::absolute(dir)?,
                },
                None => ag_core::Home::locate()?,
            };
            let report =
                server::import::import(&server, &from, &server::import::Options { replace })?;
            let mut lines = Vec::new();
            if report.copied.is_empty() {
                lines.push(format!(
                    "nothing new to copy from {}: {} files already match",
                    from.root.display(),
                    report.same
                ));
            } else {
                let counts: Vec<String> = report
                    .copied
                    .iter()
                    .map(|(folder, n)| format!("{n} in {folder}"))
                    .collect();
                lines.push(format!(
                    "copied from {}: {}",
                    from.root.display(),
                    counts.join(", ")
                ));
            }
            if !report.skipped.is_empty() {
                lines.push(format!(
                    "left behind {} links or other entries that are not files: {}",
                    report.skipped.len(),
                    report.skipped.join(", ")
                ));
            }
            if let Some(history) = report.history {
                lines.push(format!("the store's history is kept at {history}"));
            }
            lines
        }
        ServerAction::Person { action } => {
            let db = server.open()?;
            match action {
                PersonAction::Add { name, label } => {
                    let person = db.add_person(&name)?;
                    let token = db.add_person_token(&person.name, &label)?;
                    shown_once(&person.name, token)
                }
                PersonAction::List => {
                    let people = db.people()?;
                    if people.is_empty() {
                        vec!["no people yet: add one with `ag server person add <name>`".into()]
                    } else {
                        people
                            .into_iter()
                            .map(|p| format!("{}\tsince {}", p.name, server::utc(p.created_at)))
                            .collect()
                    }
                }
                PersonAction::Remove { name } => {
                    db.remove_person(&name)?;
                    vec![format!(
                        "{name} removed: their tokens and agent sessions no longer work"
                    )]
                }
            }
        }
        ServerAction::Token { action } => {
            let db = server.open()?;
            match action {
                TokenAction::Add { person, label } => {
                    let found = db.person(&person)?;
                    let token = db.add_person_token(&found.name, &label)?;
                    shown_once(&found.name, token)
                }
                TokenAction::List => db
                    .tokens()?
                    .into_iter()
                    .map(|t| {
                        let kind = match &t.session {
                            Some(session) => format!("agent session {session}"),
                            None => "person".to_string(),
                        };
                        let state = if t.revoked {
                            "revoked".to_string()
                        } else {
                            match t.expires_at {
                                Some(at) if at <= server::db::now() => "expired".to_string(),
                                Some(at) => format!("until {}", server::utc(at)),
                                None => "live".to_string(),
                            }
                        };
                        let label = if t.label.is_empty() {
                            String::new()
                        } else {
                            format!("\t{}", t.label)
                        };
                        format!("{}\t{}\t{kind}\t{state}{label}", t.id, t.person)
                    })
                    .collect(),
                TokenAction::Revoke { id } => {
                    db.revoke_token(id)?;
                    vec![format!("token {id} revoked")]
                }
            }
        }
        ServerAction::Sessions => {
            let sessions = server.open()?.live_sessions()?;
            if sessions.is_empty() {
                vec!["no agent sessions".to_string()]
            } else {
                sessions
                    .into_iter()
                    .map(|s| {
                        format!(
                            "{}\t{}, started by {}, on {}\tsince {}\tseen {}",
                            s.id,
                            s.agent,
                            s.person,
                            s.machine,
                            server::utc(s.started_at),
                            server::utc(s.last_seen_at)
                        )
                    })
                    .collect()
            }
        }
        ServerAction::Log { limit } => server
            .open()?
            .events(limit)?
            .into_iter()
            .map(|e| {
                format!(
                    "{}\t{}\t{} {}",
                    server::utc(e.at),
                    e.actor,
                    e.action,
                    e.target
                )
            })
            .collect(),
    };
    Ok(lines.into())
}

// The token goes to standard output alone on its line, so a script can take
// it; the note around it says it is not shown again.
fn shown_once(person: &str, token: String) -> Vec<String> {
    vec![
        format!("token for {person} (shown once, keep it somewhere safe):"),
        token,
    ]
}
