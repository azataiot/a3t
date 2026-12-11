use crate::fs_util::unique_tag;
use crate::{Error, Result};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const CURRENT: &str = env!("CARGO_PKG_VERSION");

pub fn update(tag: Option<&str>, check: bool) -> Result<Vec<String>> {
    let source = source()?;
    let target = target()?;
    let wanted = tag.map(tag_version).transpose()?;
    let current = parse_version(CURRENT)?;
    if check {
        let temp = std::env::temp_dir();
        let scratch = Scratch::create(&temp, "az").map_err(|e| Error::io(&temp, e))?;
        let (version, _, _) = fetch_checksums(&source, tag, wanted, &scratch.0)?;
        return Ok(vec![format!(
            "az {CURRENT} is installed, the latest release is {version}"
        )]);
    }
    let real = std::env::current_exe()?
        .canonicalize()
        .map_err(|e| Error::new(format!("cannot find this az: {e}")))?;
    let started = identity(&real)?;
    let scratch = Scratch::beside(&real)?;
    let (version, parsed, sums) = fetch_checksums(&source, tag, wanted, &scratch.0)?;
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
    download(
        &source,
        Some(&release),
        &archive,
        &scratch.0,
        format!("release {release} has no {archive}"),
    )?;
    let path = scratch.0.join(&archive);
    let bytes = std::fs::read(&path).map_err(|e| Error::io(&path, e))?;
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

fn fetch_checksums(
    source: &str,
    tag: Option<&str>,
    wanted: Option<(u64, u64, u64)>,
    dir: &Path,
) -> Result<(String, (u64, u64, u64), String)> {
    let missing = match tag {
        Some(t) => format!("release {t} has no checksum file"),
        None => "the latest release has no checksum file".to_string(),
    };
    download(source, tag, "az_*_checksums.txt", dir, missing)?;
    let (version, sums) = checksums(dir)?;
    let parsed = parse_version(&version)?;
    if let (Some(t), Some(w)) = (tag, wanted)
        && w != parsed
    {
        return Err(Error::new(format!(
            "release {t} holds the checksum file of {version}"
        )));
    }
    Ok((version, parsed, sums))
}

fn checksums(dir: &Path) -> Result<(String, String)> {
    let found: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .map_err(|e| Error::io(dir, e))?
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let version = name.strip_prefix("az_")?.strip_suffix("_checksums.txt")?;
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
    use super::source_from;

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
