use crate::docs::{
    Listed, case_twin, check_part, entry_names, file_in, is_link, kind_dir, real_dir,
};
use crate::{Error, Home, Result};
use std::path::{Path, PathBuf};

pub struct Page {
    pub name: String,
    pub bytes: u64,
}

fn page_dir(home: &Home, project: &str, name: &str) -> Result<PathBuf> {
    check_part(name)?;
    let pages = kind_dir(home, project, "pages")?;
    if is_link(&pages) {
        return Err(Error::not_found(format!(
            "{} is a symlink",
            pages.display()
        )));
    }
    Ok(pages.join(name))
}

// A file becomes the page's index.html. A folder must hold an index.html
// and is copied whole. An earlier page of the same name is replaced, so no
// stale asset survives.
pub fn add(home: &Home, project: &str, name: &str, source: &Path) -> Result<()> {
    let dest = page_dir(home, project, name)?;
    let meta = std::fs::symlink_metadata(source)
        .map_err(|e| Error::new(format!("{}: {e}", source.display())))?;
    if meta.file_type().is_symlink() {
        return Err(Error::new(format!("{} is a symlink", source.display())));
    }
    if meta.is_dir() && !source.join("index.html").is_file() {
        return Err(Error::new(format!(
            "{} has no index.html",
            source.display()
        )));
    }
    if is_link(&dest) {
        return Err(Error::new(format!("{} is a symlink", dest.display())));
    }
    let pages = dest.parent().unwrap_or(&dest).to_path_buf();
    if let (Ok(src), Ok(root)) = (source.canonicalize(), pages.canonicalize())
        && src.starts_with(&root)
    {
        return Err(Error::new(
            "the source is inside the pages folder: copy it out first",
        ));
    }
    let existing = entry_names(&pages)?;
    case_twin(name, existing.iter().map(String::as_str))?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let staging = pages.join(format!(".{name}.new-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&staging)?;
    let copied = if meta.is_dir() {
        copy_tree(source, &staging)
    } else {
        std::fs::copy(source, staging.join("index.html"))
            .map(|_| ())
            .map_err(Into::into)
    };
    if let Err(e) = copied {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e);
    }
    if dest.exists() {
        std::fs::remove_dir_all(&dest)?;
    }
    std::fs::rename(&staging, &dest)?;
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    let mut seen: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let lossy = entry.file_name().to_string_lossy().to_string();
        case_twin(&lossy, seen.iter().map(String::as_str))
            .map_err(|e| Error::new(format!("{}: {e}", from.display())))?;
        seen.push(lossy);
        let kind = entry.file_type()?;
        let file = entry.file_name();
        let target = to.join(&file);
        let file = file.to_string_lossy();
        if check_part(&file).is_err() {
            return Err(Error::new(format!(
                "{} cannot be served: use letters, digits, `.`, `_` and `-`",
                entry.path().display()
            )));
        }
        if kind.is_symlink() {
            return Err(Error::new(format!(
                "{} is a symlink, which a page may not hold",
                entry.path().display()
            )));
        } else if kind.is_dir() {
            std::fs::create_dir_all(&target)?;
            copy_tree(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

pub fn list(home: &Home, project: &str) -> Result<Listed<Page>> {
    let dir = kind_dir(home, project, "pages")?;
    if !real_dir(&dir)? {
        return Ok(Listed::default());
    }
    let mut out = Listed::default();
    let read = |e: std::io::Error| format!("{}: {e}", dir.display());
    for entry in std::fs::read_dir(&dir).map_err(|e| Error::new(read(e)))? {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                out.unreadable.push(read(e));
                continue;
            }
        };
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let path = entry.path();
        if check_part(&name).is_err() {
            continue;
        }
        match real_dir(&path).and_then(|dir| if dir { size(&path).map(Some) } else { Ok(None) }) {
            Ok(None) => {}
            Ok(Some(bytes)) => out.items.push(Page { name, bytes }),
            Err(e) => out.unreadable.push(e.to_string()),
        }
    }
    out.items.sort_by(|a, b| a.name.cmp(&b.name));
    out.unreadable.sort();
    Ok(out)
}

fn size(dir: &Path) -> Result<u64> {
    let mut total = 0;
    let read = |e: std::io::Error| Error::new(format!("{}: {e}", dir.display()));
    for entry in std::fs::read_dir(dir).map_err(read)? {
        let entry = entry.map_err(read)?;
        let kind = entry.file_type().map_err(read)?;
        if kind.is_dir() {
            total += size(&entry.path())?;
        } else if kind.is_file() {
            total += entry.metadata().map_err(read)?.len();
        }
    }
    Ok(total)
}

pub fn resolve(home: &Home, project: &str, name: &str, asset: &str) -> Result<PathBuf> {
    let dir = page_dir(home, project, name)?;
    if !real_dir(&dir)? {
        return Err(Error::not_found(format!("{project} has no page {name:?}")));
    }
    let asset = if asset.is_empty() {
        "index.html"
    } else {
        asset
    };
    file_in(&dir, asset).map_err(|e| match e.kind() {
        crate::ErrorKind::NotFound => Error::not_found(format!("page {name}: {e}")),
        _ => Error::new(format!("page {name}: {e}")),
    })
}
