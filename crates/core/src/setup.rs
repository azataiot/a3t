use crate::home::{OwnWebUrl, STORE_IGNORES, VAULT_IGNORES, machine_name};
use crate::ignore::{ensure_global_entry, ensure_lines, use_store_file};
use crate::{Error, Home, Result, git};
use std::path::Path;

const TOP_FOLDERS: [&str; 3] = ["projects", "memory", "skills"];

pub struct Remotes {
    pub store: String,
    pub vault: Option<String>,
}

// A flag that is not given keeps what config.toml holds, so a later
// `az setup --web-url` never swaps the remotes of a machine set up before.
pub fn remotes(
    home: &Home,
    store: Option<String>,
    vault: Option<String>,
    no_vault: bool,
) -> Result<Remotes> {
    if home.config_file().exists() {
        let base = home.settings()?.remotes;
        return Ok(Remotes {
            store: store.unwrap_or(base.store),
            vault: if no_vault { None } else { vault.or(base.vault) },
        });
    }
    // a3t has no remote of its own: the store and the vault are the user's.
    const FIRST_RUN: &str = "this machine is not set up yet. Run `az setup --store-remote <url> --vault-remote <url>`, or with `--no-vault` in place of the vault";
    match (store, vault, no_vault) {
        (Some(store), vault @ Some(_), false) => Ok(Remotes { store, vault }),
        (Some(store), _, true) => Ok(Remotes { store, vault: None }),
        _ => Err(Error::new(FIRST_RUN)),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum GlobalIgnore {
    Keep,
    FromStore { drop: bool },
}

// `shared` goes to the store, for every machine. `here` is for this machine
// only and wins over the shared one.
#[derive(Default)]
pub struct WebUrl<'a> {
    pub shared: Option<&'a str>,
    pub here: Option<&'a str>,
}

pub fn setup(
    home: &Home,
    remotes: &Remotes,
    web_url: WebUrl,
    global_ignore: GlobalIgnore,
) -> Result<Vec<String>> {
    let shared_url = web_url.shared.map(check_web_url).transpose()?;
    let web_url = web_url.here.map(check_web_url).transpose()?;
    let store = normalize(&remotes.store, None)?;
    let vault = remotes
        .vault
        .as_deref()
        .map(|v| normalize(v, None))
        .transpose()?;
    let mut report = vec![clone_into(&store, &home.root, "store")?];
    if let Some(vault) = &vault {
        report.push(clone_into(vault, &home.vault(), "vault")?);
    }
    for folder in TOP_FOLDERS {
        std::fs::create_dir_all(home.root.join(folder))?;
    }
    if ensure_lines(&home.root.join(".gitignore"), &STORE_IGNORES, true)? {
        report.push("store .gitignore updated".to_string());
    }
    if vault.is_some() && ensure_lines(&home.vault().join(".gitignore"), &VAULT_IGNORES, true)? {
        report.push("vault .gitignore updated".to_string());
    }
    if let GlobalIgnore::FromStore { drop } = global_ignore
        && let Some(stored) = use_store_file(home, drop)?
    {
        report.push(format!(
            "git now reads the global ignore from {}",
            stored.display()
        ));
    }
    let ignore = ensure_global_entry()?;
    report.push(format!("global ignore {} holds /a3t", ignore.display()));
    // An address for all machines is also the address of this one. An older
    // own value would win here and hide it.
    let own = match (&web_url, &shared_url) {
        (Some(url), _) => OwnWebUrl::Set(url),
        (None, Some(_)) => OwnWebUrl::Drop,
        (None, None) => OwnWebUrl::Keep,
    };
    let dropped = match own {
        OwnWebUrl::Drop => home.settings().ok().and_then(|s| s.web_url),
        _ => None,
    };
    // The store takes the address first: a failure there must leave the own
    // address of this machine in place.
    let stored = match &shared_url {
        Some(url) => home.set_store_web_url(url)?,
        None => false,
    };
    if let Some(machine) = home.update_settings(&machine_name(), &store, vault.as_deref(), own)? {
        report.push(format!("config.toml written for {machine}"));
    }
    if let Some(old) = dropped {
        report.push(format!(
            "this machine no longer has its own web address {old}: it uses the one in the store"
        ));
    }
    if let Some(url) = shared_url
        && stored
    {
        report.push(format!(
            "the store holds the web address {url}, `az sync` sends it to the other machines"
        ));
    }
    Ok(report)
}

pub(crate) fn check_web_url(url: &str) -> Result<String> {
    let trimmed = url.trim_end_matches('/');
    let host = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"));
    let valid = |origin: &str| {
        let (host, port) = match origin.rsplit_once(':') {
            Some((host, port)) if !origin.ends_with(']') => (host, Some(port)),
            _ => (origin, None),
        };
        !host.is_empty()
            && !host.contains(['/', '?', '#', ' ', '@'])
            && port.is_none_or(|p| p.parse::<u16>().is_ok_and(|p| p > 0))
    };
    match host {
        Some(host) if valid(host) => Ok(trimmed.to_string()),
        _ => Err(Error::new(format!(
            "web url {url:?} must be http or https with a host, an optional port and no path"
        ))),
    }
}

// Local remotes compare by their resolved folder. A relative path given on the
// command line resolves from the current folder, but a relative origin stored
// in a clone resolves from that clone, as git itself does.
fn normalize(remote: &str, base: Option<&Path>) -> Result<String> {
    let path = Path::new(remote);
    let candidate = match base {
        Some(base) if path.is_relative() => base.join(path),
        _ => path.to_path_buf(),
    };
    if candidate.exists() {
        return Ok(candidate.canonicalize()?.display().to_string());
    }
    if is_local_relative(remote) {
        return Ok(std::path::absolute(&candidate)?.display().to_string());
    }
    Ok(remote.to_string())
}

// A URL (`ssh://…`) or an scp-style address (`git@host:path`) is not a path.
fn is_local_relative(remote: &str) -> bool {
    Path::new(remote).is_relative() && !remote.contains("://") && !remote.contains(':')
}

fn clone_into(remote: &str, dest: &Path, label: &str) -> Result<String> {
    if dest.join(".git").exists() {
        let origin = git::origin(dest).unwrap_or_default();
        if normalize(&origin, Some(dest))? != remote {
            return Err(Error::new(format!(
                "{label} at {} has origin {origin}, expected {remote}",
                dest.display()
            )));
        }
        return Ok(format!("{label} already cloned at {}", dest.display()));
    }
    if dest.exists() && std::fs::read_dir(dest)?.next().is_some() {
        return Err(Error::new(format!(
            "{} exists, is not empty and is not a git clone",
            dest.display()
        )));
    }
    git::clone(remote, dest)?;
    if !git::has_commits(dest) {
        git::run(dest, &["symbolic-ref", "HEAD", "refs/heads/main"])?;
    }
    Ok(format!("{label} cloned into {}", dest.display()))
}
