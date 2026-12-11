mod agents_cmd;
mod assets;
mod data_cmd;
mod docs_cmd;
mod secrets_cmd;
mod serve;
mod view;

use a3t_core::{
    Home, Project, config, doctor, init, rules, setup, sync, update, user_settings,
    user_settings::UserSettings, worktree_include,
};
use agents_cmd::{HookEvent, HooksAction, MemoryAction, RulesAction, SkillsAction};
use clap::{Parser, Subcommand};
use data_cmd::{DataAction, PagesAction, SheetsAction};
use docs_cmd::{CommentAction, DocsAction, ReviewRequest};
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
    /// Read or validate project settings from az.toml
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
    Sync {
        #[arg(
            long,
            help = "Take only the project of this folder; the edits of other projects stay on this machine"
        )]
        here: bool,
        #[arg(
            long,
            conflicts_with = "here",
            help = "List the changed files of each project and change nothing"
        )]
        plan: bool,
    },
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
        #[arg(
            long,
            help = "Download with gh instead of HTTPS, for a private release repo"
        )]
        gh: bool,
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
        /// Require this access token on every request (default: none, or A3T_SERVE_TOKEN)
        #[arg(long)]
        token: Option<String>,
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
enum ConfigAction {
    /// Validate the nearest az.toml or a specific file
    Check {
        #[arg(long)]
        file: Option<std::path::PathBuf>,
    },
    /// Print the bundled az.toml JSON Schema
    Schema,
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

fn run(cli: Cli) -> a3t_core::Result<Outcome> {
    if let Command::Guard = cli.command {
        return secrets_cmd::guard();
    }
    if let Command::Hook { event } = &cli.command {
        return Ok(agents_cmd::run_hook(event));
    }
    if let Command::Update { tag, check, gh } = &cli.command {
        return Ok(update::update(tag.as_deref(), *check, *gh)?.into());
    }
    if let Command::Config { action } = cli.command {
        let lines = match action {
            ConfigAction::Check { file } => {
                let path = config::check(&std::env::current_dir()?, file.as_deref())?;
                vec![path.display().to_string()]
            }
            ConfigAction::Schema => vec![config::SCHEMA.trim_end_matches('\n').to_string()],
            ConfigAction::Get { key } => {
                let project = Project::find(&std::env::current_dir()?)?;
                vec![config::get(&project, &key)?]
            }
        };
        return Ok(lines.into());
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
        } => docs_cmd::review(
            &home,
            &cwd,
            ReviewRequest {
                doc,
                user,
                project,
                done,
                poll,
                timeout,
            },
        )?,
        Command::Brief { address } => docs_cmd::brief(&home, &address)?,
        Command::Docs { action } => docs_cmd::docs(&home, &cwd, action)?,
        Command::Search {
            words,
            limit,
            kind,
            disposition,
            all,
        } => docs_cmd::search(&home, words, limit, kind, disposition, all)?,
        Command::Url { doc, user, project } => docs_cmd::url(&home, &cwd, &doc, user, project)?,
        Command::Sync { here, plan } => {
            // Only these two read the folder's project: a plain sync works
            // from any folder, also one with a broken az.toml.
            let current = || Project::find_optional(&cwd).map(|p| p.map(|p| p.name));
            if plan {
                sync::plan(&home, current()?.as_deref())?
            } else if here {
                let Some(project) = current()? else {
                    return Err(a3t_core::Error::new(format!(
                        "--here needs a folder with an az.toml, and {} has none",
                        cwd.display()
                    )));
                };
                sync::sync_project(&home, &project)?
            } else {
                sync::sync(&home)?
            }
        }
        Command::Doctor => doctor::doctor(&home, &cwd),
        Command::Key { action } => return secrets_cmd::key(&home, action),
        Command::Secrets { action } => return secrets_cmd::secrets(&home, &cwd, action),
        Command::Guard | Command::Hook { .. } | Command::Update { .. } | Command::Config { .. } => {
            unreachable!("handled above")
        }
        Command::Hooks { action } => agents_cmd::hooks(&home, action)?,
        Command::Rules { action } => agents_cmd::rules(&home, action)?,
        Command::Serve {
            listen,
            allow_hosts,
            pages_host,
            token,
        } => {
            let token = token.or_else(|| {
                std::env::var(serve::TOKEN_ENV)
                    .ok()
                    .filter(|t| !t.is_empty())
            });
            serve::serve(
                home,
                &listen,
                &allow_hosts,
                pages_host.as_deref(),
                token.as_deref(),
            )?;
            vec![]
        }
        Command::Sheets { action } => data_cmd::sheets(&home, &cwd, action)?,
        Command::Pages { action } => data_cmd::pages(&home, &cwd, action)?,
        Command::Data { action } => data_cmd::data(&home, &cwd, action)?,
        Command::Memory { action } => agents_cmd::memory(&home, &cwd, action)?,
        Command::Skills { action } => agents_cmd::skills(&home, &cwd, action)?,
        Command::Comments {
            doc,
            user,
            project,
            action,
        } => docs_cmd::comments(&home, &cwd, &doc, user, project, action)?,
    };
    Ok(lines.into())
}
