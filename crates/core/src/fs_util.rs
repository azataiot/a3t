use crate::{Error, Result};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TAG_SEQ: AtomicU64 = AtomicU64::new(0);

pub(crate) fn unique_tag() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    format!(
        "{}-{nanos}-{}",
        std::process::id(),
        TAG_SEQ.fetch_add(1, Ordering::Relaxed)
    )
}

// Writes to a fresh sibling created with O_EXCL, fsyncs, and renames into
// place so no partial write or symlink target is ever left behind.
pub(crate) fn write_atomic(
    path: &Path,
    bytes: &[u8],
    mode: Option<u32>,
    refuse_symlink: bool,
) -> Result<()> {
    if refuse_symlink && std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(Error::new(format!("{} is a symlink", path.display())));
    }
    stage(path, bytes, mode)?.publish()
}

/// New text for `path`, written and synced in a sibling file. `publish`
/// renames it into place. A staged file that is never published is removed.
pub(crate) struct Staged {
    tmp: PathBuf,
    path: PathBuf,
    done: bool,
}

pub(crate) fn stage(path: &Path, bytes: &[u8], mode: Option<u32>) -> Result<Staged> {
    let leaf = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let tmp = path.with_file_name(format!(".{leaf}.a3t-{}", unique_tag()));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    if let Some(m) = mode {
        opts.mode(m);
    }
    let mut file = opts.open(&tmp).map_err(|e| Error::io(&tmp, e))?;
    let staged = Staged {
        tmp,
        path: path.to_path_buf(),
        done: false,
    };
    file.write_all(bytes)
        .and_then(|()| match mode {
            Some(m) => file.set_permissions(std::fs::Permissions::from_mode(m)),
            None => Ok(()),
        })
        .and_then(|()| file.sync_all())
        .map_err(|e| Error::io(path, e))?;
    Ok(staged)
}

impl Staged {
    pub(crate) fn publish(mut self) -> Result<()> {
        std::fs::rename(&self.tmp, &self.path).map_err(|e| Error::io(&self.path, e))?;
        self.done = true;
        Ok(())
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.done {
            let _ = std::fs::remove_file(&self.tmp);
        }
    }
}

pub(crate) fn ensure_private_dir(dir: &Path) -> Result<()> {
    let normalized: PathBuf = dir.components().collect();
    if std::fs::symlink_metadata(&normalized).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(Error::new(format!("{} is a symlink", dir.display())));
    }
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&normalized)
        .map_err(|e| Error::io(dir, e))?;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_DIRECTORY)
        .open(&normalized)
        .map_err(|e| {
            if e.raw_os_error() == Some(libc::ELOOP) {
                Error::new(format!("{} is a symlink", dir.display()))
            } else {
                Error::io(dir, e)
            }
        })?;
    file.set_permissions(std::fs::Permissions::from_mode(0o700))
        .map_err(|e| Error::io(dir, e))?;
    Ok(())
}

pub(crate) fn create_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_file_name(format!(".a3t-pending-{}", unique_tag()));
    let mut file = std::fs::File::create_new(&tmp)?;
    let publish = file
        .write_all(bytes)
        .and_then(|()| file.sync_all())
        .and_then(|()| std::fs::hard_link(&tmp, path));
    let cleanup = std::fs::remove_file(&tmp);
    publish.and(cleanup)
}

#[cfg(test)]
mod tests {
    use super::{ensure_private_dir, unique_tag};
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn ensure_private_dir_refuses_symlink_and_preserves_target_mode() {
        let root = std::env::temp_dir().join(format!("a3t-fs-util-test-{}", unique_tag()));
        let target = root.join("target");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755)).unwrap();

        let link = root.join("config-link");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let err = ensure_private_dir(&link).unwrap_err();
        assert!(err.to_string().contains("symlink"), "got: {err}");
        let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            mode, 0o755,
            "symlink target permissions must stay unchanged"
        );

        let link_with_slash = std::path::PathBuf::from(format!("{}/", link.display()));
        let err = ensure_private_dir(&link_with_slash).unwrap_err();
        assert!(err.to_string().contains("symlink"), "got: {err}");
        let mode = std::fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o755);

        let _ = std::fs::remove_dir_all(&root);
    }
}
