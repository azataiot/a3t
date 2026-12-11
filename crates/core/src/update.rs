use crate::fs_util::unique_tag;
use crate::{Error, Result};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

const CURRENT: &str = env!("CARGO_PKG_VERSION");
const GITHUB_API: &str = "https://api.github.com";
// Caps on what one answer may hold, so that a wrong server cannot fill
// the memory.
const API_LIMIT: u64 = 8 << 20;
const CHECKSUMS_LIMIT: u64 = 1 << 20;
const ARCHIVE_LIMIT: u64 = 512 << 20;

// `with_gh` downloads with `gh`, which also reads a private release repo.
// Without it, az reads the public release API and downloads over HTTPS.
pub fn update(tag: Option<&str>, check: bool, with_gh: bool) -> Result<Vec<String>> {
    let source = source()?;
    let target = target()?;
    let via = if with_gh {
        Via::Gh
    } else {
        Via::Https(Https::new(&source))
    };
    let wanted = tag.map(tag_version).transpose()?;
    let current = parse_version(CURRENT)?;
    if check {
        let temp = std::env::temp_dir();
        let scratch = Scratch::create(&temp, "az").map_err(|e| Error::io(&temp, e))?;
        let (version, ..) = fetch_checksums(&via, &source, tag, wanted, &scratch.0)?;
        return Ok(vec![format!(
            "az {CURRENT} is installed, the latest release is {version}"
        )]);
    }
    let real = std::env::current_exe()?
        .canonicalize()
        .map_err(|e| Error::new(format!("cannot find this az: {e}")))?;
    let started = identity(&real)?;
    let scratch = Scratch::beside(&real)?;
    let (version, parsed, sums, assets) = fetch_checksums(&via, &source, tag, wanted, &scratch.0)?;
    match tag {
        None if parsed <= current => {
            return Ok(vec![format!("az {CURRENT} is the latest release")]);
        }
        Some(_) if parsed == current => {
            return Ok(vec![format!("az {CURRENT} is already installed")]);
        }
        _ => {}
    }

    let archive = format!("az-{target}.tar.gz");
    let release = format!("v{version}");
    let missing = format!("release {release} has no {archive}");
    let bytes = match &via {
        Via::Gh => {
            download(&source, Some(&release), &archive, &scratch.0, missing)?;
            let path = scratch.0.join(&archive);
            std::fs::read(&path).map_err(|e| Error::io(&path, e))?
        }
        Via::Https(https) => {
            let url = assets
                .iter()
                .find(|a| a.name == archive)
                .map(|a| a.url.as_str())
                .ok_or_else(|| Error::not_found(missing))?;
            https.download(url, &archive, ARCHIVE_LIMIT)?
        }
    };
    let expected = sums
        .lines()
        .find_map(|line| {
            let (hash, name) = line.split_once(char::is_whitespace)?;
            let name = name.trim_start().trim_start_matches('*');
            (name == archive).then(|| hash.to_ascii_lowercase())
        })
        .ok_or_else(|| {
            Error::new(format!(
                "the checksum file of {release} has no line for {archive}: az is unchanged"
            ))
        })?;
    if hex(&Sha256::digest(&bytes)) != expected {
        return Err(Error::new(format!(
            "{archive} does not match its checksum: az is unchanged"
        )));
    }

    let fresh = unpack(&bytes, &scratch.0, &archive)?;
    let installed = std::fs::metadata(&real).map_err(|e| Error::io(&real, e))?;
    std::fs::set_permissions(
        &fresh,
        std::fs::Permissions::from_mode(installed.permissions().mode() & 0o777),
    )
    .map_err(|e| Error::io(&fresh, e))?;
    let want = format!("az {version}");
    let out = Command::new(&fresh)
        .arg("--version")
        .output()
        .map_err(|e| Error::new(format!("the new az does not start: {e}: az is unchanged")))?;
    if !out.status.success() {
        return Err(Error::new(format!(
            "the new az does not start: {}: az is unchanged",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let printed = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if printed != want {
        return Err(Error::new(format!(
            "the new az printed {printed}, not {want}: az is unchanged"
        )));
    }

    let name = real
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "az".to_string());
    let previous = real.with_file_name(format!("{name}.previous"));
    let lock_path = real.with_file_name(format!(".{name}.update.lock"));
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(&lock_path)
        .map_err(|e| Error::io(&lock_path, e))?;
    lock.lock().map_err(|e| Error::io(&lock_path, e))?;
    if identity(&real)? != started {
        return Err(Error::new(format!(
            "another update replaced {} while this one ran: run az --version to see the installed version",
            real.display()
        )));
    }
    let link = scratch.0.join("previous");
    std::fs::hard_link(&real, &link).map_err(|e| Error::io(&link, e))?;
    std::fs::rename(&link, &previous).map_err(|e| Error::io(&previous, e))?;
    std::fs::File::open(&fresh)
        .and_then(|f| f.sync_all())
        .map_err(|e| Error::io(&fresh, e))?;
    std::fs::rename(&fresh, &real).map_err(|e| Error::io(&real, e))?;
    Ok(vec![
        format!(
            "updated az {CURRENT} -> {version} in {} (previous kept as {name}.previous)",
            real.display()
        ),
        next_steps(parsed >= current).to_string(),
        "restart az serve if it runs from this binary".to_string(),
    ])
}

// The rules link is its own step: it stops on a store with no global
// rules, and the hooks must still install. An older release can lack the
// newer flags, so its advice names none.
fn next_steps(newer: bool) -> &'static str {
    if newer {
        "next: az hooks install --all --permissions, az rules install --all, az skills install --all, then az doctor"
    } else {
        "next: az hooks install --all, az rules install --all, az skills install --all, then az doctor"
    }
}

fn source() -> Result<String> {
    let runtime = std::env::var("A3T_RELEASE_REPO").ok();
    source_from(
        cfg!(debug_assertions),
        runtime.as_deref(),
        option_env!("A3T_RELEASE_REPO"),
    )
}

fn source_from(
    allow_runtime: bool,
    runtime: Option<&str>,
    compiled: Option<&str>,
) -> Result<String> {
    let runtime = allow_runtime
        .then_some(runtime)
        .flatten()
        .filter(|r| !r.is_empty());
    let repo = runtime
        .or_else(|| compiled.filter(|r| !r.is_empty()))
        .ok_or_else(|| {
            if allow_runtime {
                Error::new(
                    "this az is a source build: run just update in the checkout, or set A3T_RELEASE_REPO",
                )
            } else {
                Error::new("this az is a source build: run just update in the checkout")
            }
        })?;
    let parts: Vec<&str> = repo.split('/').collect();
    if parts.len() != 2 || parts.iter().any(|p| p.is_empty() || p.starts_with('-')) {
        return Err(Error::invalid(format!(
            "A3T_RELEASE_REPO must be owner/name, not {repo}"
        )));
    }
    Ok(repo.to_string())
}

// The release API. A debug build reads A3T_RELEASE_API at run time, so
// that the tests can serve releases over plain HTTP. A release build
// always asks GitHub, and over HTTPS only, redirects included.
fn api() -> (String, bool) {
    let runtime = std::env::var("A3T_RELEASE_API").ok();
    api_from(cfg!(debug_assertions), runtime.as_deref())
}

fn api_from(allow_runtime: bool, runtime: Option<&str>) -> (String, bool) {
    match allow_runtime
        .then_some(runtime)
        .flatten()
        .filter(|r| !r.is_empty())
    {
        Some(url) => (url.trim_end_matches('/').to_string(), false),
        None => (GITHUB_API.to_string(), true),
    }
}

fn target() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok("aarch64-apple-darwin"),
        ("linux", "x86_64") => Ok("x86_64-unknown-linux-gnu"),
        ("linux", "aarch64") => Ok("aarch64-unknown-linux-gnu"),
        (os, arch) => Err(Error::new(format!("no release build for {os} {arch}"))),
    }
}

fn parse_version(text: &str) -> Result<(u64, u64, u64)> {
    let bad = || Error::invalid(format!("not a version of the form X.Y.Z: {text}"));
    let parts = text
        .split('.')
        .map(|p| {
            let digits = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
            if digits && (p == "0" || !p.starts_with('0')) {
                p.parse::<u64>().map_err(|_| bad())
            } else {
                Err(bad())
            }
        })
        .collect::<Result<Vec<u64>>>()?;
    match parts[..] {
        [major, minor, patch] => Ok((major, minor, patch)),
        _ => Err(bad()),
    }
}

fn tag_version(tag: &str) -> Result<(u64, u64, u64)> {
    tag.strip_prefix('v')
        .ok_or_else(|| Error::invalid(format!("a release tag looks like v0.2.0, not {tag}")))
        .and_then(parse_version)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn identity(path: &Path) -> Result<(u64, u64)> {
    let meta = std::fs::metadata(path).map_err(|e| Error::io(path, e))?;
    Ok((meta.dev(), meta.ino()))
}

// Removes the temp folder on every return, the error paths included.
struct Scratch(PathBuf);

impl Scratch {
    fn create(parent: &Path, name: &str) -> std::io::Result<Scratch> {
        let path = parent.join(format!(".{name}.update-{}", unique_tag()));
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Scratch(path))
    }

    fn beside(real: &Path) -> Result<Scratch> {
        let dir = real
            .parent()
            .ok_or_else(|| Error::new(format!("{} has no folder", real.display())))?;
        let name = real
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "az".to_string());
        match Scratch::create(dir, &name) {
            Ok(scratch) => Ok(scratch),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                Err(Error::permission(format!(
                    "cannot write {}: run az update as the owner of {}",
                    dir.display(),
                    real.display()
                )))
            }
            Err(e) => Err(Error::io(dir, e)),
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn gh(cmd: &mut Command) -> Result<Output> {
    cmd.output().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            Error::not_found("install gh from https://cli.github.com, then run gh auth login")
        }
        _ => Error::new(format!("cannot run gh: {e}")),
    })
}

fn download(
    source: &str,
    tag: Option<&str>,
    pattern: &str,
    dir: &Path,
    missing: String,
) -> Result<()> {
    let mut cmd = Command::new("gh");
    cmd.args(["release", "download"]);
    if let Some(t) = tag {
        cmd.arg(t);
    }
    cmd.args(["--repo", source, "--pattern", pattern, "--dir"])
        .arg(dir);
    let out = gh(&mut cmd)?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    // gh prints these when the release exists but holds no asset that the
    // pattern names.
    if err.contains("no assets match the file pattern") || err.contains("no assets to download") {
        return Err(Error::not_found(missing));
    }
    if !gh(Command::new("gh").args(["auth", "status"]))?
        .status
        .success()
    {
        return Err(Error::new(format!(
            "cannot download from {source}: run gh auth login"
        )));
    }
    Err(Error::new(format!("gh release download failed: {err}")))
}

enum Via {
    Gh,
    Https(Https),
}

// One asset of a release, as the release API lists it.
struct Asset {
    name: String,
    url: String,
}

struct Https {
    agent: ureq::Agent,
    api: String,
}

impl Https {
    fn new(source: &str) -> Https {
        let (api, https_only) = api();
        let agent = ureq::Agent::config_builder()
            .https_only(https_only)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_global(Some(Duration::from_secs(600)))
            .user_agent(format!("a3t/{CURRENT}"))
            .build()
            .new_agent();
        let api = format!("{api}/repos/{source}/releases");
        Https { agent, api }
    }

    // The assets of the release of `tag`, or of the latest release.
    fn assets(&self, source: &str, tag: Option<&str>) -> Result<Vec<Asset>> {
        let url = match tag {
            Some(t) => format!("{}/tags/{t}", self.api),
            None => format!("{}/latest", self.api),
        };
        let mut resp = self
            .agent
            .get(&url)
            .header("Accept", "application/vnd.github+json")
            .call()
            .map_err(|e| Error::new(format!("cannot reach the releases of {source}: {e}")))?;
        match resp.status().as_u16() {
            200 => {}
            404 => {
                let what = match tag {
                    Some(t) => format!("release {t} is not in {source}"),
                    None => format!("{source} has no release"),
                };
                return Err(Error::not_found(format!(
                    "{what}: for a private release repo, run az update --gh"
                )));
            }
            status @ (403 | 429) => {
                return Err(refused(
                    "the release lookup",
                    status,
                    ": try again later, or run az update --gh",
                ));
            }
            status => {
                return Err(Error::new(format!(
                    "GitHub answered {status} for the releases of {source}"
                )));
            }
        }
        let body = resp
            .body_mut()
            .with_config()
            .limit(API_LIMIT)
            .read_to_string()
            .map_err(|e| Error::new(format!("cannot read the release list of {source}: {e}")))?;
        let bad = || Error::new(format!("the release API of {source} gave no asset list"));
        let json: serde_json::Value = serde_json::from_str(&body).map_err(|_| bad())?;
        json.get("assets")
            .and_then(|a| a.as_array())
            .ok_or_else(bad)?
            .iter()
            .map(|a| {
                let name = a.get("name").and_then(|v| v.as_str());
                let url = a.get("browser_download_url").and_then(|v| v.as_str());
                match (name, url) {
                    (Some(name), Some(url)) => Ok(Asset {
                        name: name.to_string(),
                        url: url.to_string(),
                    }),
                    _ => Err(bad()),
                }
            })
            .collect()
    }

    fn download(&self, url: &str, name: &str, limit: u64) -> Result<Vec<u8>> {
        let mut resp = self
            .agent
            .get(url)
            .header("Accept", "application/octet-stream")
            .call()
            .map_err(|e| Error::new(format!("cannot download {name}: {e}")))?;
        match resp.status().as_u16() {
            200 => {}
            status @ (403 | 429) => {
                // gh downloads from the same asset host, so --gh is no way
                // around a refusal here.
                return Err(refused(
                    &format!("the download of {name}"),
                    status,
                    ": try again later",
                ));
            }
            status => {
                return Err(Error::new(format!(
                    "cannot download {name}: the server answered {status}"
                )));
            }
        }
        resp.body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(|e| Error::new(format!("cannot download {name}: {e}")))
    }
}

// GitHub answers 403 or 429 to an unauthenticated client past its hourly
// limit. A gh login raises the API limit, so only the lookup names --gh.
fn refused(what: &str, status: u16, advice: &str) -> Error {
    Error::new(format!(
        "GitHub refused {what} ({status}), often a rate limit{advice}"
    ))
}

type Checksums = (String, (u64, u64, u64), String, Vec<Asset>);

fn fetch_checksums(
    via: &Via,
    source: &str,
    tag: Option<&str>,
    wanted: Option<(u64, u64, u64)>,
    dir: &Path,
) -> Result<Checksums> {
    let missing = match tag {
        Some(t) => format!("release {t} has no checksum file"),
        None => "the latest release has no checksum file".to_string(),
    };
    let (version, sums, assets) = match via {
        Via::Gh => {
            download(source, tag, "az_*_checksums.txt", dir, missing)?;
            let (version, sums) = checksums(dir)?;
            (version, sums, Vec::new())
        }
        Via::Https(https) => {
            let assets = https.assets(source, tag)?;
            let found: Vec<(&str, &Asset)> = assets
                .iter()
                .filter_map(|a| Some((checksum_version(&a.name)?, a)))
                .collect();
            let (version, asset) = match &found[..] {
                [] => return Err(Error::not_found(missing)),
                [one] => *one,
                _ => {
                    return Err(Error::new(format!(
                        "the release holds {} checksum files, not one",
                        found.len()
                    )));
                }
            };
            let bytes = https.download(&asset.url, &asset.name, CHECKSUMS_LIMIT)?;
            let sums = String::from_utf8(bytes)
                .map_err(|_| Error::new(format!("{} is not text", asset.name)))?;
            (version.to_string(), sums, assets)
        }
    };
    let parsed = parse_version(&version)?;
    if let (Some(t), Some(w)) = (tag, wanted)
        && w != parsed
    {
        return Err(Error::new(format!(
            "release {t} holds the checksum file of {version}"
        )));
    }
    Ok((version, parsed, sums, assets))
}

fn checksum_version(name: &str) -> Option<&str> {
    name.strip_prefix("az_")?.strip_suffix("_checksums.txt")
}

fn checksums(dir: &Path) -> Result<(String, String)> {
    let found: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .map_err(|e| Error::io(dir, e))?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let version = checksum_version(&name)?;
            Some((version.to_string(), entry.path()))
        })
        .collect();
    match &found[..] {
        [(version, path)] => {
            let text = std::fs::read_to_string(path).map_err(|e| Error::io(path, e))?;
            Ok((version.clone(), text))
        }
        _ => Err(Error::new(format!(
            "the release holds {} checksum files, not one",
            found.len()
        ))),
    }
}

fn unpack(archive: &[u8], scratch: &Path, name: &str) -> Result<PathBuf> {
    let into = scratch.join("unpacked");
    std::fs::create_dir(&into).map_err(|e| Error::io(&into, e))?;
    let mut child = Command::new("tar")
        .args(["-xzf", "-", "-C"])
        .arg(&into)
        .arg("az")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Error::new(format!("cannot run tar: {e}")))?;
    if let Some(mut stdin) = child.stdin.take() {
        // A tar that stops early closes the pipe. Its exit status reports it.
        let _ = stdin.write_all(archive);
    }
    let out = child
        .wait_with_output()
        .map_err(|e| Error::new(format!("cannot run tar: {e}")))?;
    if !out.status.success() {
        return Err(Error::new(format!(
            "cannot unpack {name}: {}: az is unchanged",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let fresh = into.join("az");
    if !std::fs::symlink_metadata(&fresh).is_ok_and(|m| m.is_file()) {
        return Err(Error::new(format!(
            "{name} holds no az file: az is unchanged"
        )));
    }
    Ok(fresh)
}

#[cfg(test)]
mod tests {
    use super::{api_from, checksum_version, source_from};

    #[test]
    fn release_builds_ask_github_over_https_only() {
        assert_eq!(
            api_from(false, Some("http://127.0.0.1:9")),
            ("https://api.github.com".to_string(), true)
        );
        assert_eq!(
            api_from(false, None),
            ("https://api.github.com".to_string(), true)
        );
        assert_eq!(
            api_from(true, Some("http://127.0.0.1:9/")),
            ("http://127.0.0.1:9".to_string(), false)
        );
        assert_eq!(
            api_from(true, Some("")),
            ("https://api.github.com".to_string(), true)
        );
    }

    #[test]
    fn checksum_file_names_give_their_version() {
        assert_eq!(checksum_version("az_0.7.1_checksums.txt"), Some("0.7.1"));
        assert_eq!(checksum_version("az-x86_64-unknown-linux-gnu.tar.gz"), None);
    }

    #[test]
    fn release_builds_ignore_runtime_release_repo_override() {
        assert_eq!(
            source_from(false, Some("other/repo"), Some("owner/app")).unwrap(),
            "owner/app"
        );
        assert!(source_from(false, Some("other/repo"), None).is_err());
        assert_eq!(
            source_from(true, Some("acme/myapp"), None).unwrap(),
            "acme/myapp"
        );
    }
}
