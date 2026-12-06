use crate::{Error, Home, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Doc {
    pub name: String,
    pub path: PathBuf,
    pub meta: BTreeMap<String, String>,
}

// What a folder holds, and every entry in it that could not be read. An
// entry that cannot be read but is surely one, such as a doc file, is still
// listed. A folder the server may not enter is not, since nobody can say
// what it holds.
#[derive(Debug)]
pub struct Listed<T> {
    pub items: Vec<T>,
    pub unreadable: Vec<String>,
}

impl<T> Default for Listed<T> {
    fn default() -> Self {
        Listed {
            items: Vec::new(),
            unreadable: Vec::new(),
        }
    }
}

impl Doc {
    pub fn title(&self) -> String {
        self.meta
            .get("title")
            .cloned()
            .unwrap_or_else(|| self.name.clone())
    }

    // The folder of the doc: its index.md, its comments, its hand-off
    // records and its other files.
    pub fn dir(&self) -> &Path {
        self.path.parent().unwrap_or(&self.path)
    }

    pub fn comments_dir(&self) -> PathBuf {
        self.dir().join(COMMENTS)
    }

    pub fn provenance_dir(&self) -> PathBuf {
        self.dir().join(PROVENANCE)
    }
}

pub const INDEX: &str = "index.md";

/// The path segment under a doc page that serves the files of its folder.
/// The other segments there are actions, such as `send` and `diff`.
pub const FILES: &str = "files";
const COMMENTS: &str = "comments";
const PROVENANCE: &str = "provenance";

// a3t owns these names in a doc folder. Each other name is free.
pub fn is_reserved(name: &str) -> bool {
    [INDEX, COMMENTS, PROVENANCE]
        .iter()
        .any(|r| name.eq_ignore_ascii_case(r))
}

// Project and doc names reach the file system, so each one must be a single
// plain path part: letters, digits, `.`, `_` and `-`, not starting with `.`.
pub fn check_part(part: &str) -> Result<()> {
    let ok = !part.is_empty()
        && !part.starts_with('.')
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(())
    } else {
        Err(Error::not_found(format!("{part:?} is not a valid name")))
    }
}

// On a case-insensitive file system, `Run` and `run` are one file. A new
// name that differs from an existing one only in case is refused.
pub(crate) fn case_twin<'a>(name: &str, existing: impl IntoIterator<Item = &'a str>) -> Result<()> {
    match existing
        .into_iter()
        .find(|e| *e != name && e.eq_ignore_ascii_case(name))
    {
        Some(e) => Err(Error::new(format!(
            "{name:?} differs from {e:?} only in case"
        ))),
        None => Ok(()),
    }
}

// Each part of the path must be a plain name, and no folder or file on the
// way may be a symlink, so a request never leaves `dir`.
pub(crate) fn file_in(dir: &Path, rel: &str) -> Result<PathBuf> {
    let mut path = dir.to_path_buf();
    for part in rel.split('/') {
        check_part(part)?;
        path.push(part);
        if is_link(&path) {
            return Err(Error::not_found(format!("{rel} is a symlink")));
        }
    }
    if !path.is_file() {
        return Err(Error::not_found(format!("no file {rel:?}")));
    }
    Ok(path)
}

const IMAGE_TYPES: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "svg"];

pub fn is_image(rel: &str) -> bool {
    rel.rsplit_once('.')
        .is_some_and(|(_, ext)| IMAGE_TYPES.contains(&ext.to_ascii_lowercase().as_str()))
}

// A doc serves each file of its folder. Its own text, its comments and its
// hand-off records are read only through the doc page.
pub fn asset(doc: &Doc, rel: &str) -> Result<PathBuf> {
    if rel.split('/').next().is_none_or(is_reserved)
        || rel.split('/').any(|part| TOOL_FOLDERS.contains(&part))
    {
        return Err(Error::not_found(format!(
            "doc {} has no file {rel:?}",
            doc.name
        )));
    }
    file_in(doc.dir(), rel)
}

// Tool folders that a doc can hold, such as the virtual environment of a
// uv project. The store never tracks them.
pub const TOOL_FOLDERS: [&str; 3] = [".venv", "__pycache__", "node_modules"];
pub const STORE_IGNORES: [&str; 6] = [
    "/projects/*/docs/**/.venv/",
    "/projects/*/docs/**/__pycache__/",
    "/projects/*/docs/**/node_modules/",
    "/user/docs/**/.venv/",
    "/user/docs/**/__pycache__/",
    "/user/docs/**/node_modules/",
];

// The files of a doc beside its index.md, as paths in its folder. Reserved
// names, hidden entries, tool folders and symlinks are left out, as a
// request for them is refused.
pub fn files(doc: &Doc) -> Result<Vec<String>> {
    fn go(dir: &Path, prefix: &str, out: &mut Vec<String>) -> Result<()> {
        for entry in std::fs::read_dir(dir).map_err(|e| Error::io(dir, e))? {
            let entry = entry.map_err(|e| Error::io(dir, e))?;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if check_part(&name).is_err()
                || TOOL_FOLDERS.contains(&name.as_str())
                || prefix.is_empty() && is_reserved(&name)
            {
                continue;
            }
            let kind = entry.file_type().map_err(|e| Error::io(dir, e))?;
            let rel = format!("{prefix}{name}");
            if kind.is_dir() {
                go(&entry.path(), &format!("{rel}/"), out)?;
            } else if kind.is_file() {
                out.push(rel);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    go(doc.dir(), "", &mut out)?;
    out.sort();
    Ok(out)
}

// Every name in a folder, so a case check also sees the entries that a list
// could not read.
pub(crate) fn entry_names(dir: &Path) -> Result<Vec<String>> {
    let read = |e: std::io::Error| Error::new(format!("{}: {e}", dir.display()));
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(read(e)),
    };
    entries
        .map(|e| {
            e.map(|e| e.file_name().to_string_lossy().into_owned())
                .map_err(read)
        })
        .collect()
}

// A file system that ignores case finds `PLAN.md` for `plan.md`, but git
// knows only the spelling on disk, so the doc path takes that one. A name
// that two entries share apart from case stays as asked.
fn stored_spelling(dir: &Path, path: &Path) -> PathBuf {
    let Ok(rel) = path.strip_prefix(dir) else {
        return path.to_path_buf();
    };
    let mut out = dir.to_path_buf();
    for part in rel.components() {
        let wanted = part.as_os_str().to_string_lossy().to_string();
        let names = entry_names(&out).unwrap_or_default();
        let stored = if names.contains(&wanted) {
            wanted
        } else {
            let mut hits = names
                .into_iter()
                .filter(|n| n.eq_ignore_ascii_case(&wanted));
            match (hits.next(), hits.next()) {
                (Some(one), None) => one,
                _ => wanted,
            }
        };
        out.push(stored);
    }
    out
}

// The project folder of a doc in the URL can differ in case from the one
// on disk as well, so the spelling starts at the store root.
pub(crate) fn stored_path(home: &Home, path: &Path) -> PathBuf {
    stored_spelling(&home.root, path)
}

// The project folder and the doc name as stored on disk, since a name that
// was asked can differ from them in case.
pub fn stored_names(home: &Home, doc: &Doc) -> (Option<String>, String) {
    let own = doc.path.parent();
    let name = own
        .and_then(|p| p.file_name())
        .map_or_else(|| doc.name.clone(), |n| n.to_string_lossy().into_owned());
    let project = own
        .and_then(|p| p.strip_prefix(home.projects()).ok())
        .and_then(|rel| rel.components().next())
        .map(|c| c.as_os_str().to_string_lossy().into_owned());
    (project, name)
}

// Write to a new file beside the target, then rename, so a failed write
// leaves the old file whole.
pub(crate) fn write_atomic(path: &Path, text: &str) -> Result<()> {
    crate::fs_util::write_atomic(path, text.as_bytes(), None, true)
}

// The web view refuses a symlink it finds under the store. The check and
// the read are separate calls, so this holds against links that sync or a
// user leave in place, not against a writer that swaps a folder in between.
pub(crate) fn is_link(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

// Only a path that is not there counts as absent. A folder the server may
// not enter is an error, so a list never looks empty when it is unread.
pub(crate) fn real_dir(path: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => Err(Error::not_found(format!(
            "{} is a symlink, which the web view does not follow",
            path.display()
        ))),
        Ok(m) => Ok(m.is_dir()),
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(false)
        }
        Err(e) => Err(Error::io(path, e)),
    }
}

fn project_folders(home: &Home) -> Result<Vec<String>> {
    if !real_dir(&home.projects())? {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in std::fs::read_dir(home.projects())? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            out.push(entry.file_name().to_string_lossy().to_string());
        }
    }
    out.sort();
    Ok(out)
}

pub fn projects(home: &Home) -> Result<Vec<String>> {
    let mut out = project_folders(home)?;
    out.retain(|n| check_part(n).is_ok());
    Ok(out)
}

// Project folders whose names cannot be a single plain path part, so no
// page can address them.
pub fn unservable_projects(home: &Home) -> Result<Vec<String>> {
    let mut out = project_folders(home)?;
    out.retain(|n| check_part(n).is_err());
    Ok(out)
}

// The folder of one kind (docs, sheets, pages) in a project, refused when
// the project or any folder on the way is a symlink.
pub(crate) fn kind_dir(home: &Home, project: &str, kind: &str) -> Result<PathBuf> {
    check_part(project)?;
    if !real_dir(&home.projects())? || !real_dir(&home.project(project))? {
        return Err(Error::not_found(format!("no project {project:?}")));
    }
    Ok(home.project(project).join(kind))
}

// Docs belong to one project, or to the user when they span projects. The
// user scope has the same layout as a project folder.
#[derive(Debug, Clone, Copy)]
pub enum Scope<'a> {
    Project(&'a str),
    User,
}

impl Scope<'_> {
    fn label(&self) -> String {
        match self {
            Scope::Project(name) => name.to_string(),
            Scope::User => "your user scope".to_string(),
        }
    }

    pub fn web_path(&self) -> String {
        match self {
            Scope::Project(name) => format!("/p/{name}/docs"),
            Scope::User => "/u/docs".to_string(),
        }
    }
}

// One page of the web view, from its path or from a full address that a
// user pasted. Each name must be a plain path part, so a route never
// reaches outside the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Home,
    Search,
    UiFeedback,
    Project(String),
    Doc {
        project: Option<String>,
        name: String,
    },
    Sheet {
        project: String,
        name: String,
    },
}

impl Route {
    // Drops the scheme, the host, a query, a fragment and one trailing slash.
    pub fn parse(input: &str) -> Result<Route> {
        let input = input.trim();
        let refused = |why: String| Error::invalid(format!("{input:?} {why}"));
        let cut = input.find(['?', '#']).map_or(input, |at| &input[..at]);
        let path = match cut.split_once("://") {
            Some((scheme, rest))
                if scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https") =>
            {
                rest.find('/').map_or("/", |at| &rest[at..])
            }
            Some(_) => return Err(refused("is not an http or https address".to_string())),
            None if cut.starts_with('/') && !cut.starts_with("//") => cut,
            None => {
                return Err(refused(
                    "is not a web path or address: give one such as /p/<project>/docs/<doc>"
                        .to_string(),
                ));
            }
        };
        let path = match path.strip_suffix('/') {
            Some(rest) if !rest.is_empty() => rest,
            _ => path,
        };
        if path == "/" {
            return Ok(Route::Home);
        }
        let parts: Vec<&str> = path[1..].split('/').collect();
        for part in &parts {
            check_part(part)
                .map_err(|_| refused(format!("holds {part:?}, which is not a valid name")))?;
        }
        let owned = |s: &str| s.to_string();
        match parts.as_slice() {
            ["search"] => Ok(Route::Search),
            ["ui-feedback"] => Ok(Route::UiFeedback),
            ["p", p] => Ok(Route::Project(owned(p))),
            ["u", "docs", d] => Ok(Route::Doc {
                project: None,
                name: owned(d),
            }),
            ["p", p, "docs", d] => Ok(Route::Doc {
                project: Some(owned(p)),
                name: owned(d),
            }),
            ["p", p, "sheets", s] => Ok(Route::Sheet {
                project: owned(p),
                name: owned(s),
            }),
            _ => Err(refused(format!("names no page of the web view: {path}"))),
        }
    }

    pub fn path(&self) -> String {
        match self {
            Route::Home => "/".to_string(),
            Route::Search => "/search".to_string(),
            Route::UiFeedback => "/ui-feedback".to_string(),
            Route::Project(p) => format!("/p/{p}"),
            Route::Doc {
                project: Some(p),
                name,
            } => format!("/p/{p}/docs/{name}"),
            Route::Doc {
                project: None,
                name,
            } => format!("/u/docs/{name}"),
            Route::Sheet { project, name } => format!("/p/{project}/sheets/{name}"),
        }
    }
}

pub fn url(home: &Home, scope: Scope, name: &str) -> Result<String> {
    let base = home.web_url()?.ok_or_else(|| {
        Error::new(format!(
            "{} has no web_url: run `az setup --web-url <address>`",
            home.config_file().display()
        ))
    })?;
    let doc = find(home, scope, name)?;
    Ok(format!("{base}{}/{}", scope.web_path(), doc.name))
}

pub(crate) fn docs_dir(home: &Home, scope: Scope) -> Result<PathBuf> {
    match scope {
        Scope::Project(project) => kind_dir(home, project, "docs"),
        Scope::User => {
            if std::fs::symlink_metadata(home.user()).is_err() {
                return Ok(home.user().join("docs"));
            }
            let dir = home.user().join("docs");
            let not_folder = |path: &Path| {
                std::fs::symlink_metadata(path)
                    .is_ok_and(|m| !m.is_dir() && !m.file_type().is_symlink())
            };
            if !real_dir(&home.user())? || not_folder(&dir) {
                let bad = if not_folder(&dir) { dir } else { home.user() };
                return Err(Error::new(format!("{} is not a folder", bad.display())));
            }
            Ok(home.user().join("docs"))
        }
    }
}

pub fn docs(home: &Home, scope: Scope) -> Result<Listed<Doc>> {
    let files = doc_files(home, scope)?;
    let mut unreadable = files.unreadable;
    let mut out = Vec::new();
    for DocFile { name, path } in files.items {
        let meta = match std::fs::read_to_string(&path) {
            Ok(text) => frontmatter(&text),
            Err(e) => {
                unreadable.push(format!("{}: {e}", path.display()));
                BTreeMap::new()
            }
        };
        out.push(Doc { name, path, meta });
    }
    unreadable.sort();
    Ok(Listed {
        items: out,
        unreadable,
    })
}

pub(crate) struct DocFile {
    pub name: String,
    pub path: PathBuf,
}

// The docs of a scope by name and file, without reading any of them.
pub(crate) fn doc_files(home: &Home, scope: Scope) -> Result<Listed<DocFile>> {
    let dir = docs_dir(home, scope)?;
    if !real_dir(&dir)? {
        return Ok(Listed::default());
    }
    let mut out = Vec::new();
    let mut unreadable = Vec::new();
    for entry in std::fs::read_dir(&dir)? {
        let entry = entry?;
        let Ok(file) = entry.file_name().into_string() else {
            continue;
        };
        let kind = entry.file_type()?;
        let path = entry.path();
        // A folder is a doc when it holds a plain `index.md`. One the server
        // may not enter is reported, never taken for a plain folder.
        if !kind.is_dir() || check_part(&file).is_err() {
            continue;
        }
        let index = path.join(INDEX);
        match std::fs::symlink_metadata(&index) {
            Ok(m) if m.is_file() => {}
            Ok(_) => continue,
            Err(e) if absent(&e) => continue,
            Err(e) => {
                unreadable.push(format!("{}: {e}", path.display()));
                continue;
            }
        }
        out.push(DocFile {
            name: file,
            path: index,
        });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    unreadable.sort();
    Ok(Listed {
        items: out,
        unreadable,
    })
}

pub fn find(home: &Home, scope: Scope, name: &str) -> Result<Doc> {
    check_part(name)?;
    let dir = docs_dir(home, scope)?;
    let label = scope.label();
    if !real_dir(&dir)? {
        return Err(Error::not_found(format!("{label} has no doc {name:?}")));
    }
    let missing = || Error::not_found(format!("{label} has no doc {name:?}"));
    let folder = dir.join(name);
    let index = folder.join(INDEX);
    for (path, want_dir) in [(&folder, true), (&index, false)] {
        match std::fs::symlink_metadata(path) {
            Ok(m) if m.is_dir() == want_dir && (want_dir || m.is_file()) => {}
            Ok(_) => return Err(missing()),
            Err(e) if absent(&e) => return Err(missing()),
            Err(e) => return Err(Error::io(path, e)),
        }
    }
    let path = stored_path(home, &index);
    let text = std::fs::read_to_string(&path).map_err(|e| Error::io(&path, e))?;
    let meta = frontmatter(&text);
    Ok(Doc {
        name: name.to_string(),
        path,
        meta,
    })
}

fn absent(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

// `projects: [alpha, beta]` or `projects: alpha` in a user doc. As in YAML,
// ` #` starts a comment.
pub fn linked_projects(doc: &Doc) -> Vec<String> {
    list_field(doc, "projects")
}

/// The datasets that the `data:` field of a doc names.
pub fn datasets(doc: &Doc) -> Vec<String> {
    list_field(doc, "data")
}

fn list_field(doc: &Doc, key: &str) -> Vec<String> {
    doc.meta
        .get(key)
        .map(|v| v.split(" #").next().unwrap_or(""))
        .map(|v| v.trim().trim_start_matches('[').trim_end_matches(']'))
        .unwrap_or("")
        .split(',')
        .map(|p| p.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

// The scopes of the store: the user scope, then each project.
fn scopes(home: &Home) -> Result<Vec<Option<String>>> {
    let mut out = vec![None];
    out.extend(projects(home)?.into_iter().map(Some));
    Ok(out)
}

fn scope_of(project: &Option<String>) -> Scope<'_> {
    project.as_deref().map_or(Scope::User, Scope::Project)
}

fn store_rel(home: &Home, path: &Path) -> String {
    path.strip_prefix(&home.root)
        .unwrap_or(path)
        .display()
        .to_string()
}

// A `<name>.md` file directly in a docs folder is left from before every doc
// was a folder. It is no doc: no list shows it, and `az docs fold` moves it.
pub fn flat_docs(home: &Home, scope: Scope) -> Result<Vec<String>> {
    let dir = docs_dir(home, scope)?;
    if !real_dir(&dir)? {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let names = entry_names(&dir)?;
    for name in &names {
        let path = dir.join(name);
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        // A comment log or record folder that a fold left behind, with no
        // flat doc that it belongs to. A folder with its own `index.md` is a
        // doc whose name only ends the same way.
        let leftover = [".comments", ".provenance"].iter().any(|suffix| {
            name.strip_suffix(suffix)
                .is_some_and(|doc| !names.contains(&format!("{doc}.md")))
        }) && !path.join("index.md").is_file();
        if name.ends_with(".md") && meta.is_file() || leftover && meta.is_dir() {
            out.push(store_rel(home, &path));
        }
    }
    out.sort();
    Ok(out)
}

// The flat docs of the whole store, for `az doctor`.
pub fn all_flat_docs(home: &Home) -> Result<Vec<String>> {
    let mut out = Vec::new();
    for project in scopes(home)? {
        out.extend(flat_docs(home, scope_of(&project))?);
    }
    Ok(out)
}

pub fn flat_doc_line(path: &str) -> String {
    if path.ends_with(".md") {
        return format!("flat doc: {path} is no doc. Run `az docs fold` to make it a folder");
    }
    let (doc, kind) = path
        .rsplit_once('.')
        .map_or((path, ""), |(doc, kind)| (doc, kind));
    format!(
        "flat doc: {path} belongs to no doc. Move it to {doc}/{kind}/ by hand, or remove it if {doc}/{kind}/ already holds it"
    )
}

// One flat doc and the folders that belong to it.
struct Flat {
    name: String,
    comments: bool,
    provenance: bool,
}

// Turns each flat doc of the store into a folder: `<name>.md` becomes
// `<name>/index.md`, and `<name>.comments/` and `<name>.provenance/` move
// into it. Every target is checked before the first move. Each scope gets
// one commit, which moves what git holds and leaves a local edit to the
// next sync and its screen.
pub fn fold(home: &Home) -> Result<Vec<String>> {
    let _turn = crate::sync::take_turn(&home.root)?;
    let in_git = home.root.join(".git").exists();
    if in_git && !crate::git::succeeds(&home.root, &["diff", "--cached", "--quiet"]) {
        return Err(Error::new(
            "the store has staged changes. Run `az sync` first, then fold",
        ));
    }
    let mut plan = Vec::new();
    let mut blocked = Vec::new();
    for project in scopes(home)? {
        let dir = docs_dir(home, scope_of(&project))?;
        if !real_dir(&dir)? {
            continue;
        }
        let names = entry_names(&dir)?;
        let mut flats = Vec::new();
        for file in &names {
            let Some(name) = file.strip_suffix(".md") else {
                continue;
            };
            let path = dir.join(file);
            if !std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
                continue;
            }
            check_part(name).map_err(|_| {
                Error::new(format!(
                    "{} has a name that cannot be a doc folder: rename it, then fold",
                    store_rel(home, &path)
                ))
            })?;
            let own = [
                format!("{name}.md"),
                format!("{name}.comments"),
                format!("{name}.provenance"),
            ];
            if let Some(taken) = names
                .iter()
                .find(|n| !own.contains(n) && n.eq_ignore_ascii_case(name))
            {
                blocked.push(store_rel(home, &dir.join(taken)));
                continue;
            }
            let is_dir = |suffix: &str| {
                std::fs::symlink_metadata(dir.join(format!("{name}.{suffix}")))
                    .is_ok_and(|m| m.is_dir())
            };
            flats.push(Flat {
                name: name.to_string(),
                comments: is_dir("comments"),
                provenance: is_dir("provenance"),
            });
        }
        if !flats.is_empty() {
            plan.push((project, dir, flats));
        }
    }
    if !blocked.is_empty() {
        return Err(Error::new(format!(
            "nothing was moved: these names are taken, so a flat doc cannot become a folder there. Rename one side, then fold again: {}",
            blocked.join(", ")
        )));
    }
    if plan.is_empty() {
        return Ok(vec!["no flat docs: every doc is a folder".to_string()]);
    }
    let mut report = Vec::new();
    for (project, dir, flats) in plan {
        let scope = scope_of(&project);
        let before = doc_files(home, scope)?.items.len();
        for flat in &flats {
            let folder = dir.join(&flat.name);
            std::fs::create_dir(&folder).map_err(|e| Error::io(&folder, e))?;
            let mut moves = vec![(format!("{}.md", flat.name), INDEX)];
            if flat.comments {
                moves.push((format!("{}.comments", flat.name), COMMENTS));
            }
            if flat.provenance {
                moves.push((format!("{}.provenance", flat.name), PROVENANCE));
            }
            for (from, to) in moves {
                let from = dir.join(from);
                let to = folder.join(to);
                let (from_rel, to_rel) = (store_rel(home, &from), store_rel(home, &to));
                let tracked = in_git
                    && !crate::git::run(
                        &home.root,
                        &["--literal-pathspecs", "ls-files", "--", &from_rel],
                    )?
                    .trim()
                    .is_empty();
                if tracked {
                    crate::git::run(
                        &home.root,
                        &["--literal-pathspecs", "mv", "--", &from_rel, &to_rel],
                    )?;
                }
                if std::fs::symlink_metadata(&from).is_ok() {
                    std::fs::rename(&from, &to).map_err(|e| Error::io(&from, e))?;
                }
            }
        }
        let after = doc_files(home, scope)?.items.len();
        let label = project.as_deref().unwrap_or("user");
        if after != before + flats.len() {
            return Err(Error::new(format!(
                "{label}: {before} folder docs and {} flat docs became {after} docs. Check the docs folder by hand",
                flats.len()
            )));
        }
        let count = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
        let line = format!(
            "{label}: folded {}, {}, {}",
            count(flats.len(), "doc"),
            count(flats.iter().filter(|f| f.comments).count(), "comment log"),
            count(
                flats.iter().filter(|f| f.provenance).count(),
                "provenance folder"
            ),
        );
        if in_git && !crate::git::succeeds(&home.root, &["diff", "--cached", "--quiet"]) {
            let message = format!("az: fold the flat docs of {label}");
            crate::git::run(&home.root, &["commit", "--quiet", "-m", &message])?;
        }
        report.push(line);
    }
    Ok(report)
}

// A doctor line when the user scope cannot be read safely, none when it is
// fine or absent.
pub fn user_scope_problem(home: &Home) -> Option<String> {
    docs(home, Scope::User).err().map(|e| e.to_string())
}

fn split_frontmatter(text: &str) -> Option<(&str, &str)> {
    let rest = text
        .strip_prefix("---\r\n")
        .or_else(|| text.strip_prefix("---\n"))?;
    let mut offset = 0;
    for chunk in rest.split_inclusive('\n') {
        let line = chunk.trim_end_matches(['\r', '\n']);
        if line == "---" {
            let fm = &rest[..offset];
            let after = &rest[offset + chunk.len()..];
            return Some((fm, after));
        }
        offset += chunk.len();
    }
    let tail = &rest[offset..];
    if tail.trim_end_matches('\r') == "---" {
        return Some((&rest[..offset], ""));
    }
    None
}

fn strip_quotes(value: &str) -> &str {
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

pub fn frontmatter(text: &str) -> BTreeMap<String, String> {
    let mut meta = BTreeMap::new();
    let Some((fm, _)) = split_frontmatter(text) else {
        return meta;
    };
    let mut list_key: Option<String> = None;
    let mut list_items: Vec<String> = Vec::new();
    let flush =
        |key: &mut Option<String>, items: &mut Vec<String>, meta: &mut BTreeMap<String, String>| {
            if let Some(k) = key.take()
                && !items.is_empty()
            {
                meta.insert(k, std::mem::take(items).join(", "));
            } else {
                items.clear();
            }
        };
    for raw in fm.lines() {
        let line = raw.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix([' ', '\t']) {
            if list_key.is_some()
                && let Some(item) = rest.trim_start().strip_prefix("- ")
            {
                let item = item.split(" #").next().unwrap_or(item).trim();
                let item = strip_quotes(item);
                if !item.is_empty() {
                    list_items.push(item.to_string());
                }
            }
            continue;
        }
        flush(&mut list_key, &mut list_items, &mut meta);
        if let Some((key, value)) = line.split_once(':') {
            let key = key.trim().to_string();
            let value = value.trim();
            if value.is_empty() {
                list_key = Some(key);
            } else {
                meta.insert(key, strip_quotes(value).to_string());
            }
        }
    }
    flush(&mut list_key, &mut list_items, &mut meta);
    meta
}

// A doc in one of these states, or with one of these dispositions, needs no
// more work. Every other doc is active, also a partial one.
const FINISHED: [&str; 4] = ["done", "final", "declined", "superseded"];
const FINISHED_DISPOSITIONS: [&str; 2] = ["archive", "superseded"];

pub fn is_finished(status: &str, disposition: &str) -> bool {
    FINISHED.iter().any(|f| same_value(f, status))
        || FINISHED_DISPOSITIONS
            .iter()
            .any(|f| same_value(f, disposition))
}

/// The one comparison of a frontmatter value, such as `type:` or
/// `disposition:`, with a wanted value: trimmed and case-insensitive.
pub fn same_value(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

impl Doc {
    pub fn is_finished(&self) -> bool {
        let field = |key: &str| self.meta.get(key).map(String::as_str).unwrap_or("");
        is_finished(field("status"), field("disposition"))
    }
}

pub fn body(text: &str) -> &str {
    split_frontmatter(text)
        .map(|(_, after)| after.trim_start_matches(['\r', '\n']))
        .unwrap_or(text)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionOption {
    pub label: String,
    pub recommended: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionBlock {
    pub key: String,
    pub prompt: String,
    pub multi: bool,
    pub typed: bool,
    pub valid: bool,
    pub options: Vec<QuestionOption>,
}

#[derive(Debug, Clone)]
pub struct RenderedDoc {
    pub html: String,
    pub headings: Vec<Heading>,
    pub questions: Vec<QuestionBlock>,
}

fn slugify(text: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
    }
    let slug = slug.trim_end_matches('-').to_string();
    if slug.is_empty() {
        "section".to_string()
    } else {
        slug
    }
}

fn unique_slug(base: &str, seen: &mut std::collections::HashMap<String, usize>) -> String {
    let count = seen.entry(base.to_string()).or_insert(0);
    *count += 1;
    if *count == 1 {
        base.to_string()
    } else {
        format!("{base}-{}", *count)
    }
}

fn question_token(index: usize) -> String {
    format!("A3TQUESTIONBLOCKTOKEN{index}END")
}

#[derive(Default)]
pub struct ParsedQuestions {
    markdown: String,
    pub blocks: Vec<QuestionBlock>,
    pub errors: Vec<String>,
}

pub fn document_questions(markdown: &str) -> ParsedQuestions {
    let content = body(markdown);
    let prefix = &markdown[..markdown.len() - content.len()];
    extract_questions(content, prefix.lines().count())
}

fn extract_questions(body: &str, line_offset: usize) -> ParsedQuestions {
    if !body.contains(":::question") {
        return ParsedQuestions {
            markdown: body.to_owned(),
            ..Default::default()
        };
    }
    let line_starts: Vec<_> = std::iter::once(0)
        .chain(body.match_indices('\n').map(|(offset, _)| offset + 1))
        .collect();
    let mut code_lines = vec![false; line_starts.len()];
    for (event, span) in pulldown_cmark::Parser::new(body).into_offset_iter() {
        if matches!(
            event,
            pulldown_cmark::Event::Start(pulldown_cmark::Tag::CodeBlock(_))
        ) {
            let start = line_starts.partition_point(|&offset| offset <= span.start) - 1;
            let end = line_starts.partition_point(|&offset| offset < span.end);
            code_lines[start..end].fill(true);
        }
    }
    let mut errors = Vec::new();
    let mut out = Vec::new();
    let mut questions = Vec::new();
    let mut seen_keys = std::collections::HashMap::new();
    let lines: Vec<&str> = body.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if code_lines[i] {
            out.push(line.to_string());
            i += 1;
            continue;
        }
        if trimmed == ":::question" || trimmed.starts_with(":::question ") {
            let header_rest = trimmed.strip_prefix(":::question").unwrap_or("").trim();
            let mut end = i + 1;
            let mut aborted = false;
            while end < lines.len() && lines[end].trim() != ":::" {
                let inner = lines[end].trim();
                if inner == ":::question" || inner.starts_with(":::question ") || code_lines[end] {
                    aborted = true;
                    break;
                }
                end += 1;
            }
            if !aborted && end < lines.len() {
                let block_lines = &lines[i + 1..end];
                let line = line_offset + i + 1;
                if let Some(q) =
                    parse_question(header_rest, block_lines, &mut seen_keys, line, &mut errors)
                {
                    let indent = &lines[i][..lines[i].len() - lines[i].trim_start().len()];
                    let idx = questions.len();
                    questions.push(q);
                    out.push(String::new());
                    out.push(format!("{indent}{}", question_token(idx)));
                    out.push(String::new());
                    i = end + 1;
                    continue;
                }
            } else if header_rest
                .split_whitespace()
                .any(|word| word.starts_with("mode="))
            {
                errors.push(format!(
                    "line {} ({header_rest}): close the question with :::",
                    line_offset + i + 1
                ));
            }
        }
        out.push(line.to_string());
        i += 1;
    }

    ParsedQuestions {
        markdown: out.join("\n"),
        blocks: questions,
        errors,
    }
}

fn parse_question(
    header_rest: &str,
    lines: &[&str],
    seen_keys: &mut std::collections::HashMap<String, usize>,
    line_number: usize,
    errors: &mut Vec<String>,
) -> Option<QuestionBlock> {
    let error_count = errors.len();
    let modes: Vec<_> = header_rest
        .split_whitespace()
        .filter_map(|t| t.strip_prefix("mode="))
        .collect();
    let mode = modes.first().copied();
    let typed = mode.is_some();
    let mut key = header_rest
        .split_whitespace()
        .find_map(|tok| tok.strip_prefix("key=").or_else(|| tok.strip_prefix("id=")))
        .map(|v| v.trim_matches('"').trim_matches('\'').to_string());
    let mut multi = header_rest
        .split_whitespace()
        .any(|t| t == "multi" || t.eq_ignore_ascii_case("multi=true"));
    let mut prompt_parts = Vec::new();
    let mut options: Vec<QuestionOption> = Vec::new();
    let mut recommended_name: Option<String> = None;

    for raw in lines {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("key:") {
            let v = rest.trim().trim_matches('"');
            if !v.is_empty() {
                key = Some(v.to_string());
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("multi:") {
            multi = rest.trim().eq_ignore_ascii_case("true");
            continue;
        }
        if let Some(rest) = line
            .strip_prefix("Recommended:")
            .or_else(|| line.strip_prefix("recommended:"))
        {
            let v = rest.trim();
            if !v.is_empty() {
                recommended_name = Some(v.to_string());
            }
            continue;
        }
        if let Some(opt) = line
            .strip_prefix("- [ ] ")
            .or_else(|| line.strip_prefix("* [ ] "))
            .or_else(|| line.strip_prefix("- [x] "))
            .or_else(|| line.strip_prefix("- [X] "))
        {
            let trimmed = opt.trim();
            let rec = trimmed.ends_with("(Recommended)") || trimmed.ends_with("(recommended)");
            let label = trimmed
                .strip_suffix("(Recommended)")
                .or_else(|| trimmed.strip_suffix("(recommended)"))
                .unwrap_or(trimmed)
                .trim()
                .to_string();
            if !label.is_empty() {
                options.push(QuestionOption {
                    label,
                    recommended: rec,
                });
            }
            continue;
        }
        prompt_parts.push(line.trim_start_matches('#').trim());
    }

    if let Some(rec) = recommended_name {
        for opt in &mut options {
            if opt.label.eq_ignore_ascii_case(&rec) {
                opt.recommended = true;
            }
        }
    }

    let prompt = prompt_parts.join(" ");
    if !typed && prompt.is_empty() && options.is_empty() {
        return None;
    }
    if let Some(mode) = mode {
        let key = key.as_deref().unwrap_or("");
        let mut report =
            |message: &str| errors.push(format!("line {line_number} ({key}): {message}"));
        if key.is_empty() || key != slugify(key) || key.len() > 72 {
            report(
                "give the question a stable lowercase key of at most 72 letters, digits or hyphens",
            );
        }
        if seen_keys.contains_key(&slugify(key)) {
            report("give each question a unique key");
        }
        if modes.len() != 1
            || header_rest
                .split_whitespace()
                .any(|t| t == "multi" || t.starts_with("multi="))
            || lines.iter().any(|l| l.trim().starts_with("multi:"))
        {
            report("use one mode declaration");
        }
        if !matches!(mode, "single" | "multiple" | "boolean") {
            report("choose mode=single, boolean, or multiple");
        }
        multi = mode == "multiple";
        if prompt.is_empty() || options.len() < 2 {
            report("write a prompt and at least two choices");
        }
        let labels: std::collections::BTreeSet<_> =
            options.iter().map(|o| o.label.as_str()).collect();
        if labels.len() != options.len() {
            report("give each choice a distinct label");
        }
        if mode == "boolean" && labels != ["Yes", "No"].into_iter().collect() {
            report("use Yes and No for a boolean question");
        }
        if options.iter().filter(|o| o.recommended).count() != 1 {
            report("mark exactly one choice (Recommended)");
        }
    }
    let raw_key = key.unwrap_or_else(|| slugify(&prompt));
    let mut safe_key: String = slugify(&raw_key).chars().take(72).collect();
    safe_key = safe_key.trim_end_matches('-').to_string();
    if safe_key.is_empty() {
        safe_key = "question".to_string();
    }
    let mut key = unique_slug(&safe_key, seen_keys);
    while key != safe_key && seen_keys.contains_key(&key) {
        key = unique_slug(&safe_key, seen_keys);
    }
    seen_keys.entry(key.clone()).or_insert(1);
    Some(QuestionBlock {
        key,
        prompt,
        multi,
        typed,
        valid: errors.len() == error_count,
        options,
    })
}

pub fn next_question<'a>(
    questions: &'a [QuestionBlock],
    answers: &[crate::comments::QuestionAnswer],
    after: Option<&str>,
) -> Option<&'a QuestionBlock> {
    let start = questions
        .iter()
        .position(|q| Some(q.key.as_str()) == after)
        .map_or(0, |i| i + 1);
    questions[start..]
        .iter()
        .chain(&questions[..start])
        .find(|q| !answers.iter().any(|a| a.question == q.key))
}

pub fn render_questions_into_html(
    html: &str,
    questions: &[QuestionBlock],
    answers: &[crate::comments::QuestionAnswer],
    action_url: &str,
) -> String {
    use pulldown_cmark_escape::escape_html;
    let mut out = html.to_string();
    for (idx, q) in questions.iter().enumerate() {
        let answer = answers.iter().find(|a| a.question == q.key);
        let mut card = String::new();
        card.push_str("<form class=\"q-card");
        if answer.is_some() {
            card.push_str(" is-answered");
        }
        card.push_str("\" tabindex=\"-1\" id=\"a3t_question-");
        card.push_str(&q.key);
        card.push_str("\" method=\"post\" action=\"");
        let _ = escape_html(&mut card, action_url);
        card.push_str("\" data-question=\"");
        let _ = escape_html(&mut card, &q.key);
        card.push_str("\"><input type=\"hidden\" name=\"question\" value=\"");
        let _ = escape_html(&mut card, &q.key);
        card.push_str("\"><div class=\"q-head\"><span class=\"q-eyebrow\">");
        card.push_str(&format!("Question {} of {}", idx + 1, questions.len()));
        card.push_str("</span></div>");
        if let Some(a) = answer {
            card.push_str("<details><summary><strong>");
            let _ = escape_html(&mut card, &q.prompt);
            card.push_str("</strong> &middot; ");
            let _ = escape_html(&mut card, &a.choices.join(", "));
            if !a.note.is_empty() {
                card.push(' ');
                let _ = escape_html(&mut card, &a.note);
            }
            card.push_str(" <span class=\"q-edit\">Edit answer</span></summary>");
        }
        card.push_str("<fieldset><legend class=\"q-prompt\">");
        let _ = escape_html(&mut card, &q.prompt);
        card.push_str("</legend>");
        if !q.options.is_empty() {
            let input_type = if q.multi { "checkbox" } else { "radio" };
            card.push_str("<div class=\"q-options\">");
            for opt in &q.options {
                let checked = answer.is_some_and(|a| a.listed_choices().contains(&opt.label));
                card.push_str("<label class=\"q-opt\"><input type=\"");
                card.push_str(input_type);
                card.push_str("\" name=\"choices\" value=\"");
                let _ = escape_html(&mut card, &opt.label);
                card.push('"');
                if q.typed && !q.multi {
                    card.push_str(" required");
                }
                if checked {
                    card.push_str(" checked");
                }
                card.push_str("><span class=\"q-opt-label\">");
                let _ = escape_html(&mut card, &opt.label);
                card.push_str("</span>");
                if opt.recommended {
                    card.push_str("<span class=\"q-rec\">Recommended</span>");
                }
                card.push_str("</label>");
            }
            let custom = answer.and_then(|a| a.custom_choice.as_deref());
            card.push_str("<div class=\"q-opt q-custom\"><label><input type=\"");
            card.push_str(input_type);
            card.push_str("\" name=\"choices\" value=\"\"");
            if custom.is_some() {
                card.push_str(" checked");
            }
            card.push_str("><span id=\"a3t_custom-label-");
            card.push_str(&q.key);
            card.push_str("\">Write my own answer</span></label><input class=\"q-custom-text\" type=\"text\" name=\"custom_choice\" aria-labelledby=\"a3t_custom-label-");
            card.push_str(&q.key);
            card.push_str("\" value=\"");
            let _ = escape_html(&mut card, custom.unwrap_or_default());
            card.push_str("\"></div>");
            card.push_str("</div>");
        }
        card.push_str("<div class=\"q-foot\"><input class=\"q-note\" type=\"text\" aria-label=\"Optional note\" name=\"note\" placeholder=\"");
        card.push_str(if !q.options.is_empty() {
            "Optional note"
        } else {
            "Optional note or custom choice"
        });
        card.push_str("\" value=\"");
        if let Some(a) = answer {
            let _ = escape_html(&mut card, &a.note);
        }
        card.push_str("\">");
        let next = next_question(questions, answers, Some(&q.key)).filter(|next| next.key != q.key);
        if answer.is_none()
            && let Some(next) = next
        {
            card.push_str("<a class=\"q-skip\" href=\"#a3t_question-");
            card.push_str(&next.key);
            card.push_str("\">Skip for now</a>");
        }
        card.push_str("<button type=\"submit\" class=\"q-save\">");
        card.push_str(if answer.is_some() {
            "Update answer"
        } else if next.is_some() {
            "Save and next"
        } else {
            "Save and finish"
        });
        card.push_str("</button></div><p class=\"q-status\" role=\"status\"></p></fieldset>");
        if answer.is_some() {
            card.push_str("</details>");
        }
        card.push_str("</form>");

        let token = format!("<p>{}</p>", question_token(idx));
        out = out.replacen(&token, &card, 1);
    }
    out
}

pub fn render(markdown: &str, docs_url: &str, doc: &Doc) -> String {
    render_rich(markdown, docs_url, doc).html
}

// Renders a single already-stripped markdown block for diff views without
// replacing `:::question` blocks with placeholder tokens.
pub fn render_diff_block(block: &str, docs_url: &str, doc: &Doc) -> String {
    render_body(block, docs_url, doc, false).html
}

fn callout_kind(first_line: &str) -> Option<(&'static str, &'static str, &str)> {
    let trimmed = first_line.trim_start();
    for (marker, cls, label) in [
        ("[!NOTE]", "note", "Note"),
        ("[!TIP]", "tip", "Tip"),
        ("[!IMPORTANT]", "important", "Important"),
        ("[!WARNING]", "warning", "Warning"),
        ("[!CAUTION]", "caution", "Caution"),
    ] {
        if let Some(rest) = trimmed.strip_prefix(marker) {
            return Some((cls, label, rest.trim_start_matches([' ', '\n'])));
        }
    }
    None
}

// Raw HTML in a doc is shown as text, never run: a doc can quote web
// content, and the page must not execute it. `docs_url` is the web path of
// the doc's scope, such as `/p/myapp/docs`.
pub fn render_rich(markdown: &str, docs_url: &str, doc: &Doc) -> RenderedDoc {
    render_body(body(markdown), docs_url, doc, true)
}

fn markdown_options() -> pulldown_cmark::Options {
    use pulldown_cmark::Options;
    Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_GFM
}

fn gfm_callout_kind(kind: pulldown_cmark::BlockQuoteKind) -> (&'static str, &'static str) {
    use pulldown_cmark::BlockQuoteKind;
    match kind {
        BlockQuoteKind::Note => ("note", "Note"),
        BlockQuoteKind::Tip => ("tip", "Tip"),
        BlockQuoteKind::Important => ("important", "Important"),
        BlockQuoteKind::Warning => ("warning", "Warning"),
        BlockQuoteKind::Caution => ("caution", "Caution"),
    }
}

fn detect_inline_callout<'a>(
    slice: &[pulldown_cmark::Event<'a>],
) -> Option<(&'static str, &'static str, Vec<pulldown_cmark::Event<'a>>)> {
    use pulldown_cmark::{Event, Tag, TagEnd};
    if !matches!(slice.first(), Some(Event::Start(Tag::Paragraph))) {
        return None;
    }
    let mut lead = String::new();
    let mut idx = 1;
    while idx < slice.len() {
        if let Event::Text(t) = &slice[idx] {
            lead.push_str(t);
            idx += 1;
        } else {
            break;
        }
    }
    let (cls, label, rest) = callout_kind(&lead)?;
    let mut body_events = Vec::new();
    body_events.push(Event::Start(Tag::Paragraph));
    if !rest.is_empty() {
        body_events.push(Event::Text(rest.to_string().into()));
    }
    if idx < slice.len()
        && matches!(slice[idx], Event::SoftBreak | Event::HardBreak)
        && body_events.len() == 1
    {
        idx += 1;
    }
    if body_events.len() == 1 && matches!(slice.get(idx), Some(Event::End(TagEnd::Paragraph))) {
        body_events.clear();
        idx += 1;
    }
    body_events.extend(slice[idx..].iter().cloned());
    Some((cls, label, body_events))
}

const MAX_CALLOUT_DEPTH: usize = 16;

fn allocate_heading_id(base: &str, used: &mut std::collections::HashSet<String>) -> String {
    if used.insert(base.to_string()) {
        return base.to_string();
    }
    let mut n = 2usize;
    loop {
        let candidate = format!("{base}-{n}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        n += 1;
    }
}

fn transform_events<'a>(
    raw_events: &[pulldown_cmark::Event<'a>],
    headings: &mut Vec<Heading>,
    used_heading_ids: &mut std::collections::HashSet<String>,
    depth: usize,
) -> Vec<pulldown_cmark::Event<'a>> {
    use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd, html};
    use pulldown_cmark_escape::escape_html;

    let mut final_events: Vec<Event<'a>> = Vec::with_capacity(raw_events.len());
    let mut i = 0;

    while i < raw_events.len() {
        match &raw_events[i] {
            Event::Start(Tag::Heading { level, .. }) => {
                let level_num = *level as u8;
                let mut inner = Vec::new();
                let mut plain = String::new();
                i += 1;
                while i < raw_events.len() {
                    if matches!(raw_events[i], Event::End(TagEnd::Heading(_))) {
                        i += 1;
                        break;
                    }
                    match &raw_events[i] {
                        Event::Text(t) | Event::Code(t) => plain.push_str(t),
                        Event::SoftBreak | Event::HardBreak => plain.push(' '),
                        _ => {}
                    }
                    inner.push(raw_events[i].clone());
                    i += 1;
                }
                let id = allocate_heading_id(&slugify(&plain), used_heading_ids);
                let mut inner_html = String::new();
                html::push_html(&mut inner_html, inner.into_iter());
                let mut open = String::new();
                open.push_str(&format!("<h{level_num} id=\""));
                let _ = escape_html(&mut open, &id);
                open.push_str("\">");
                open.push_str(&inner_html);
                open.push_str(&format!("</h{level_num}>\n"));
                headings.push(Heading {
                    level: level_num,
                    id,
                    text: plain.trim().to_string(),
                });
                final_events.push(Event::Html(open.into()));
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                let info = match kind {
                    CodeBlockKind::Fenced(info) => info.to_string(),
                    CodeBlockKind::Indented => String::new(),
                };
                let mut code = String::new();
                i += 1;
                while i < raw_events.len() {
                    if matches!(raw_events[i], Event::End(TagEnd::CodeBlock)) {
                        i += 1;
                        break;
                    }
                    if let Event::Text(t) = &raw_events[i] {
                        code.push_str(t);
                    }
                    i += 1;
                }
                let block_html = crate::highlight::render_code_block(&info, &code);
                final_events.push(Event::Html(block_html.into()));
            }
            Event::Start(Tag::BlockQuote(kind)) if depth < MAX_CALLOUT_DEPTH => {
                let mut bq_depth = 1;
                let mut end = i + 1;
                while end < raw_events.len() && bq_depth > 0 {
                    match raw_events[end] {
                        Event::Start(Tag::BlockQuote(_)) => bq_depth += 1,
                        Event::End(TagEnd::BlockQuote(_)) => bq_depth -= 1,
                        _ => {}
                    }
                    end += 1;
                }
                let slice = &raw_events[i + 1..end - 1];
                let detected = if let Some(kind) = kind {
                    let (cls, label) = gfm_callout_kind(*kind);
                    Some((cls, label, slice.to_vec()))
                } else {
                    detect_inline_callout(slice)
                };
                if let Some((cls, label, body_events)) = detected {
                    let transformed =
                        transform_events(&body_events, headings, used_heading_ids, depth + 1);
                    final_events.push(Event::Html(
                        format!(
                            "<div class=\"callout callout-{cls}\"><p class=\"callout-title\">{label}</p>"
                        )
                        .into(),
                    ));
                    final_events.extend(transformed);
                    final_events.push(Event::Html("</div>\n".into()));
                    i = end;
                } else {
                    final_events.push(raw_events[i].clone());
                    i += 1;
                }
            }
            _ => {
                final_events.push(raw_events[i].clone());
                i += 1;
            }
        }
    }

    final_events
}

fn render_body(
    markdown_body: &str,
    docs_url: &str,
    doc: &Doc,
    parse_questions: bool,
) -> RenderedDoc {
    use pulldown_cmark::{Event, Parser, Tag, html};

    let (processed, questions) = if parse_questions {
        let parsed = extract_questions(markdown_body, 0);
        (parsed.markdown, parsed.blocks)
    } else {
        (markdown_body.to_string(), Vec::new())
    };
    let options = markdown_options();

    let raw_events: Vec<Event<'_>> = Parser::new_ext(&processed, options)
        .map(|event| match event {
            Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                let dest_url = link(safe_url(dest_url), docs_url, doc);
                if is_external(&dest_url) {
                    Event::Html(external_link(&dest_url, &title).into())
                } else {
                    Event::Start(Tag::Link {
                        link_type,
                        dest_url,
                        title,
                        id,
                    })
                }
            }
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => Event::Start(Tag::Image {
                link_type,
                dest_url: file_link(safe_url(dest_url), docs_url, doc),
                title,
                id,
            }),
            other => other,
        })
        .collect();

    let mut headings = Vec::new();
    let mut used_heading_ids = std::collections::HashSet::new();
    let final_events = transform_events(&raw_events, &mut headings, &mut used_heading_ids, 0);

    let mut out = String::new();
    html::push_html(&mut out, final_events.into_iter());
    RenderedDoc {
        html: out,
        headings,
        questions,
    }
}

pub fn read_blob(home: &Home, blob: &str) -> Result<String> {
    let ok = (blob.len() == 40 || blob.len() == 64) && blob.bytes().all(|b| b.is_ascii_hexdigit());
    if !ok {
        return Err(Error::new(format!("{blob:?} is not a git blob hash")));
    }
    crate::git::run_offline(&home.root, &["cat-file", "blob", blob])
}

// Updates frontmatter `status:` when the doc is currently in review (`draft`
// or `awaiting_approval`). Leaves any other status or doc without frontmatter
// untouched.
pub fn set_status_if_in_review(doc: &Doc, new_status: &str) -> Result<bool> {
    if is_link(&doc.path) {
        return Err(Error::new("the doc is a symlink"));
    }
    let text = std::fs::read_to_string(&doc.path)?;
    let Some((fm, after)) = split_frontmatter(&text) else {
        return Ok(false);
    };
    let eol = if text.starts_with("---\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut changed = false;
    let mut out_lines = Vec::new();
    for line in fm.lines() {
        if let Some((key, value)) = line.split_once(':')
            && !key.starts_with(' ')
            && key.trim() == "status"
        {
            let cur = strip_quotes(value.trim());
            if matches!(cur, "draft" | "awaiting_approval") {
                out_lines.push(format!("status: {new_status}"));
                changed = true;
                continue;
            }
        }
        out_lines.push(line.to_string());
    }
    if !changed {
        return Ok(false);
    }
    let closing = if after.is_empty() && !text.ends_with('\n') {
        format!("{eol}---")
    } else {
        format!("{eol}---{eol}")
    };
    let updated = format!("---{eol}{}{closing}{after}", out_lines.join(eol));
    write_atomic(&doc.path, &updated)?;
    Ok(true)
}

fn is_external(url: &str) -> bool {
    let lower = url.trim_start().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

// The parser closes the link with its own `</a>`, so only the opening tag
// is written here, escaped as the parser escapes it.
fn external_link(url: &str, title: &str) -> String {
    use pulldown_cmark_escape::{escape_href, escape_html};
    let mut out = String::from("<a href=\"");
    let _ = escape_href(&mut out, url);
    if !title.is_empty() {
        out.push_str("\" title=\"");
        let _ = escape_html(&mut out, title);
    }
    out.push_str("\" target=\"_blank\" rel=\"noopener noreferrer\">");
    out
}

// A link may lead to http, https or mail, or stay relative. Any other
// scheme, such as `javascript:` or `data:`, becomes an empty link.
fn safe_url(url: pulldown_cmark::CowStr<'_>) -> pulldown_cmark::CowStr<'_> {
    let lower = url.trim().to_ascii_lowercase();
    let scheme = lower
        .split_once(':')
        .map(|(s, _)| s)
        .filter(|s| !s.contains(['/', '?', '#']));
    match scheme {
        None | Some("http") | Some("https") | Some("mailto") => url,
        Some(_) => pulldown_cmark::CowStr::Borrowed("#"),
    }
}

// The path part of a link, and its query and fragment, which a rewrite keeps.
fn split_link(url: &str) -> Option<(&str, &str)> {
    let (path, rest) = url.split_at(url.find(['#', '?']).unwrap_or(url.len()));
    let relative = !path.is_empty() && !path.contains(':') && !path.starts_with('/');
    relative.then_some((path, rest))
}

// A link to `other.md` or `other/index.md`, from any folder, opens the doc
// `other` in the same scope, so links written for an editor also work on the web.
fn doc_link<'a>(url: pulldown_cmark::CowStr<'a>, docs_url: &str) -> pulldown_cmark::CowStr<'a> {
    let Some((path, rest)) = split_link(&url) else {
        return url;
    };
    let parts: Vec<&str> = path
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    let target = match parts.as_slice() {
        [.., parent, "index.md"] if check_part(parent).is_ok() => Some(*parent),
        [.., leaf] => leaf.strip_suffix(".md").filter(|n| check_part(n).is_ok()),
        [] => None,
    };
    match target {
        Some(name) => format!("{docs_url}/{name}{rest}").into(),
        None => url,
    }
}

// A relative link to a file of this doc's folder opens that file. The page
// address has no trailing slash, so the browser would resolve it from the
// docs folder instead. Any other relative link keeps that meaning.
fn link<'a>(
    url: pulldown_cmark::CowStr<'a>,
    docs_url: &str,
    doc: &Doc,
) -> pulldown_cmark::CowStr<'a> {
    let local = split_link(&url).is_some_and(|(path, _)| {
        let rel = path.strip_prefix("./").unwrap_or(path);
        percent_encoding::percent_decode_str(rel)
            .decode_utf8()
            .is_ok_and(|name| asset(doc, &name).is_ok())
    });
    if local {
        file_link(url, docs_url, doc)
    } else {
        doc_link(url, docs_url)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkIdentity {
    ino: u64,
    ctime: i64,
    ctime_nsec: i64,
    len: u64,
}

impl LinkIdentity {
    fn from_meta(meta: &std::fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            ino: meta.ino(),
            ctime: meta.ctime(),
            ctime_nsec: meta.ctime_nsec(),
            len: meta.len(),
        }
    }
}

#[derive(Default)]
pub struct MarkdownLinkCache {
    entries: BTreeMap<PathBuf, CachedLinks>,
}

#[derive(Clone)]
pub struct CachedLinks {
    identity: LinkIdentity,
    destinations: std::sync::Arc<[(bool, String)]>,
}

impl CachedLinks {
    pub fn resolve(&self, doc: &Doc, scope: &str) -> Vec<String> {
        self.destinations
            .iter()
            .map(|(image, target)| {
                let url = target.as_str().into();
                if *image {
                    file_link(url, scope, doc)
                } else {
                    link(url, scope, doc)
                }
            })
            .map(|url| url.into_string())
            .collect()
    }
}

impl MarkdownLinkCache {
    pub fn retain(&mut self, mut present: impl FnMut(&Path) -> bool) {
        self.entries.retain(|path, _| present(path));
    }

    pub fn identity(doc: &Doc) -> Result<LinkIdentity> {
        let meta = std::fs::symlink_metadata(&doc.path).map_err(|e| Error::io(&doc.path, e))?;
        if meta.file_type().is_symlink() {
            return Err(Error::new("the doc is a symlink"));
        }
        Ok(LinkIdentity::from_meta(&meta))
    }

    pub fn parse(doc: &Doc) -> Result<CachedLinks> {
        use pulldown_cmark::{Event, Parser, Tag};
        use std::io::Read;
        if std::fs::symlink_metadata(&doc.path)
            .map_err(|e| Error::io(&doc.path, e))?
            .file_type()
            .is_symlink()
        {
            return Err(Error::new("the doc is a symlink"));
        }
        let mut file = std::fs::File::open(&doc.path).map_err(|e| Error::io(&doc.path, e))?;
        let meta = file.metadata().map_err(|e| Error::io(&doc.path, e))?;
        let identity = LinkIdentity::from_meta(&meta);
        let mut text = String::new();
        file.read_to_string(&mut text)
            .map_err(|e| Error::io(&doc.path, e))?;
        let destinations: std::collections::BTreeSet<(bool, String)> =
            Parser::new_ext(body(&text), markdown_options())
                .filter_map(|event| match event {
                    Event::Start(Tag::Link { dest_url, .. }) => {
                        Some((false, safe_url(dest_url).into_string()))
                    }
                    Event::Start(Tag::Image { dest_url, .. }) => {
                        Some((true, safe_url(dest_url).into_string()))
                    }
                    _ => None,
                })
                .collect();
        Ok(CachedLinks {
            identity,
            destinations: destinations.into_iter().collect(),
        })
    }

    pub fn get(&self, path: &Path, identity: LinkIdentity) -> Option<CachedLinks> {
        self.entries
            .get(path)
            .filter(|entry| entry.identity == identity)
            .cloned()
    }

    pub fn insert(&mut self, path: PathBuf, entry: CachedLinks) {
        self.entries.insert(path, entry);
    }

    pub fn links(&mut self, doc: &Doc, scope: &str) -> Result<Vec<String>> {
        let identity = Self::identity(doc)?;
        let entry = match self.get(&doc.path, identity) {
            Some(entry) => entry,
            None => {
                let parsed = Self::parse(doc)?;
                self.insert(doc.path.clone(), parsed.clone());
                parsed
            }
        };
        Ok(entry.resolve(doc, scope))
    }
}

fn file_link<'a>(
    url: pulldown_cmark::CowStr<'a>,
    docs_url: &str,
    doc: &Doc,
) -> pulldown_cmark::CowStr<'a> {
    match split_link(&url) {
        Some((path, rest)) => format!(
            "{docs_url}/{}/{FILES}/{}{rest}",
            doc.name,
            path.trim_start_matches("./")
        )
        .into(),
        _ => url,
    }
}

// The id git gives the doc's bytes, so a review round names the exact text
// it was sent on.
pub fn blob(home: &Home, doc: &Doc) -> Result<String> {
    let path = doc.path.to_string_lossy();
    Ok(
        crate::git::run_offline(&home.root, &["hash-object", "--", &path])?
            .trim()
            .to_string(),
    )
}

// The id git gives the doc's bytes as they are on disk, with no filter, so
// a hand-off record compares the same way on every machine. A filter, such
// as the clean filter of LFS, can write into .git, and no read may write.
pub fn content_id(home: &Home, doc: &Doc) -> Result<String> {
    let path = doc.path.to_string_lossy();
    Ok(
        crate::git::run_offline(&home.root, &["hash-object", "--no-filters", "--", &path])?
            .trim()
            .to_string(),
    )
}

pub fn read(doc: &Doc) -> Result<String> {
    if is_link(&doc.path) {
        return Err(Error::new("the doc is a symlink"));
    }
    Ok(std::fs::read_to_string(&doc.path)?)
}

// No a3t code writes `updated_at`, so the frontmatter cannot say when a doc
// changed. One `git log` gives the max commit time of every doc folder in the
// served trees. `--cc` keeps the paths a merge changed against both sides, and
// `--no-renames` credits the folder a renamed file left.
pub fn commit_times(home: &Home) -> Result<std::collections::HashMap<String, i64>> {
    let mut times = std::collections::HashMap::new();
    if !crate::git::head_exists(&home.root)? {
        return Ok(times);
    }
    let out = crate::git::run_offline(
        &home.root,
        &[
            "-c",
            "core.quotePath=false",
            "log",
            "-z",
            "--cc",
            "--no-renames",
            "--format=%x01%ct",
            "--name-only",
            "--",
            "projects",
            "user",
        ],
    )?;
    let mut current = 0;
    let mut after_header = false;
    for field in out.split('\0') {
        if let Some(stamp) = field.strip_prefix('\u{1}') {
            current = stamp.trim().parse().unwrap_or(0);
            after_header = true;
            continue;
        }
        // git puts a newline between a commit's header and its first path.
        let path = match after_header {
            true => field.strip_prefix('\n').unwrap_or(field),
            false => field,
        };
        after_header = false;
        if let Some(folder) = doc_folder_key(path) {
            times
                .entry(folder.to_string())
                .and_modify(|existing: &mut i64| *existing = (*existing).max(current))
                .or_insert(current);
        }
    }
    Ok(times)
}

fn doc_folder_key(path: &str) -> Option<&str> {
    if let Some(rest) = path.strip_prefix("user/docs/") {
        let name_end = rest.find('/').unwrap_or(rest.len());
        return (name_end > 0).then(|| &path[.."user/docs/".len() + name_end]);
    }
    if let Some(rest) = path.strip_prefix("projects/") {
        let proj_end = rest.find('/')?;
        if proj_end == 0 {
            return None;
        }
        let after_docs = rest[proj_end + 1..].strip_prefix("docs/")?;
        let name_end = after_docs.find('/').unwrap_or(after_docs.len());
        if name_end == 0 {
            return None;
        }
        let total = "projects/".len() + proj_end + 1 + "docs/".len() + name_end;
        return Some(&path[..total]);
    }
    None
}

#[derive(Debug, Default)]
pub struct History {
    pub commits: Vec<(String, i64)>,
    pub revisions: usize,
    pub first_at: Option<i64>,
    pub first_machine: Option<String>,
}

// The commits that changed the doc file. The first one names the machine
// that synced it, when a3t made that commit. No rename search, also not
// from `log.follow`: it reads file contents, which a clone without them
// cannot give offline. A doc that moved counts from the move. No signature
// lines, also not from `log.showSignature`: each would count as a revision.
pub fn history(home: &Home, doc: &Doc) -> Result<History> {
    if !crate::git::head_exists(&home.root)? {
        return Ok(History::default());
    }
    let rel = doc
        .path
        .strip_prefix(&home.root)
        .map_err(|_| Error::new(format!("{} is not in the store", doc.path.display())))?
        .to_string_lossy()
        .to_string();
    let out = crate::git::run_offline(
        &home.root,
        &[
            "log",
            "--no-follow",
            "--no-show-signature",
            "--format=%H %ct %s",
            "--",
            &rel,
        ],
    )?;
    let lines: Vec<&str> = out.lines().filter(|l| !l.is_empty()).collect();
    let commits = lines
        .iter()
        .filter_map(|line| {
            let mut fields = line.splitn(3, ' ');
            Some((fields.next()?.to_string(), fields.next()?.parse().ok()?))
        })
        .collect();
    let first = lines
        .last()
        .and_then(|l| l.split_once(' '))
        .and_then(|(_, rest)| rest.split_once(' '));
    Ok(History {
        commits,
        revisions: lines.len(),
        first_at: first.and_then(|(t, _)| t.parse().ok()),
        first_machine: first
            .and_then(|(_, subject)| subject.strip_prefix(crate::sync::COMMIT_PREFIX))
            .map(str::to_string),
    })
}

pub fn revision_text(home: &Home, doc: &Doc, revision: &str) -> Result<String> {
    if !history(home, doc)?
        .commits
        .iter()
        .any(|(id, _)| id == revision)
    {
        return Err(Error::invalid(
            "no revision of this document matches that commit",
        ));
    }
    let rel = doc
        .path
        .strip_prefix(&home.root)
        .map_err(|_| Error::invalid("document outside the store"))?;
    crate::git::run_offline(
        &home.root,
        &["cat-file", "blob", &format!("{revision}:{}", rel.display())],
    )
}

// A doc changes when its file, its folder or its comments change. A doc
// with no commit yet falls back to its file time.
pub fn changed_at(home: &Home, doc: &Doc, times: &std::collections::HashMap<String, i64>) -> i64 {
    let own = doc
        .dir()
        .strip_prefix(&home.root)
        .map(|r| r.to_string_lossy().to_string())
        .unwrap_or_default();
    let committed = (!own.is_empty())
        .then(|| times.get(&own).copied())
        .flatten();
    committed.unwrap_or_else(|| {
        std::fs::metadata(&doc.path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_questions_report_bad_declarations_and_keep_literal_examples() {
        let block =
            ":::question key=ready mode=boolean\nReady?\n- [ ] Yes (Recommended)\n- [ ] No\n:::\n";
        for (invalid, message) in [
            (block.replace(" (Recommended)", ""), "exactly one"),
            (block.replace("No\n", "Yes\n"), "distinct"),
            (block.replace("boolean", "other"), "choose mode"),
            (block.replace("boolean", "single multi"), "one mode"),
            (block.replace("No\n", "Later\n"), "Yes and No"),
            (format!("{block}\n{block}"), "unique key"),
        ] {
            assert!(
                document_questions(&invalid)
                    .errors
                    .join(" ")
                    .contains(message)
            );
        }
        let literal = block
            .lines()
            .map(|line| format!("    {line}"))
            .collect::<Vec<_>>()
            .join("\n");
        let source = format!("~~~markdown\n{block}~~~\n\n{literal}\n\n{block}");
        let parsed = document_questions(&source);
        assert_eq!(parsed.blocks.len(), 1);
        assert!(parsed.errors.is_empty());
    }

    #[test]
    fn frontmatter_supports_crlf_single_quotes_and_multiline_lists() {
        let md = "---\r\ntitle: 'My Plan'\r\nstatus: \"draft\"\r\nprojects:\r\n  - alpha\r\n  - 'beta' # note\r\n---\r\n\r\nBody line\r\n---\r\nMore\r\n";
        let meta = frontmatter(md);
        assert_eq!(meta.get("title").map(String::as_str), Some("My Plan"));
        assert_eq!(meta.get("status").map(String::as_str), Some("draft"));
        let doc = Doc {
            name: "plan".to_string(),
            path: PathBuf::from("plan.md"),
            meta,
        };
        assert_eq!(linked_projects(&doc), vec!["alpha", "beta"]);
        assert_eq!(body(md), "Body line\r\n---\r\nMore\r\n");
    }

    #[test]
    fn doc_link_rewrites_file_and_folder_docs() {
        assert_eq!(
            doc_link("other.md".into(), "/p/app/docs").as_ref(),
            "/p/app/docs/other"
        );
        assert_eq!(
            doc_link("other/index.md#s1".into(), "/p/app/docs").as_ref(),
            "/p/app/docs/other#s1"
        );
        assert_eq!(
            doc_link("./other/index.md".into(), "/p/app/docs").as_ref(),
            "/p/app/docs/other"
        );
        assert_eq!(
            doc_link("index.md".into(), "/p/app/docs").as_ref(),
            "/p/app/docs/index"
        );
    }

    fn git_in(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn a_signed_commit_counts_one_revision_when_git_shows_signatures() {
        let root = std::env::temp_dir().join(format!(
            "a3t-signed-{}-{}",
            std::process::id(),
            crate::comments::new_id()
        ));
        let work = root.join("work");
        let docs = work.join("projects/myapp/docs");
        std::fs::create_dir_all(&docs).unwrap();
        let key = root.join("key");
        let made = std::process::Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&key)
            .output()
            .unwrap();
        assert!(made.status.success());
        let public = format!("{}.pub", key.display());
        std::fs::write(
            root.join("signers"),
            format!(
                "t@example.invalid {}",
                std::fs::read_to_string(&public).unwrap()
            ),
        )
        .unwrap();
        git_in(&root, &["init", "-q", "-b", "main", "work"]);
        for (name, value) in [
            ("gpg.format", "ssh"),
            ("user.signingkey", public.as_str()),
            (
                "gpg.ssh.allowedSignersFile",
                &root.join("signers").display().to_string(),
            ),
            ("log.showSignature", "true"),
        ] {
            git_in(&work, &["config", name, value]);
        }
        std::fs::write(docs.join("plan.md"), "a\n").unwrap();
        git_in(&work, &["add", "."]);
        git_in(&work, &["commit", "-qS", "-m", "az: sync from east"]);
        let home = Home { root: work };
        let doc = Doc {
            name: "plan".to_string(),
            path: home.root.join("projects/myapp/docs/plan.md"),
            meta: BTreeMap::new(),
        };
        let history = history(&home, &doc).unwrap();
        std::fs::remove_dir_all(&root).ok();
        assert_eq!(history.revisions, 1);
        assert_eq!(history.first_machine.as_deref(), Some("east"));
    }

    // A web host can hold a clone with no file contents, and its reads never
    // fetch. A doc that moved with an edit must still give its history there.
    #[test]
    fn the_history_of_a_moved_doc_reads_in_a_clone_without_contents_and_follow_set() {
        let root = std::env::temp_dir().join(format!(
            "a3t-history-{}-{}",
            std::process::id(),
            crate::comments::new_id()
        ));
        let work = root.join("work");
        let docs = work.join("projects/myapp/docs");
        std::fs::create_dir_all(&docs).unwrap();
        git_in(&root, &["init", "-q", "--bare", "-b", "main", "store.git"]);
        git_in(
            &root.join("store.git"),
            &["config", "uploadpack.allowFilter", "true"],
        );
        git_in(&root, &["init", "-q", "-b", "main", "work"]);
        std::fs::write(docs.join("draft.md"), "a\nb\nc\nd\n").unwrap();
        git_in(&work, &["add", "."]);
        git_in(&work, &["commit", "-qm", "az: sync from east"]);
        git_in(
            &work,
            &[
                "mv",
                "projects/myapp/docs/draft.md",
                "projects/myapp/docs/plan.md",
            ],
        );
        std::fs::write(docs.join("plan.md"), "a\nb\nc\nd\ne\n").unwrap();
        git_in(&work, &["add", "-A"]);
        git_in(&work, &["commit", "-qm", "az: sync from west"]);
        git_in(&work, &["push", "-q", "../store.git", "main"]);
        let url = format!("file://{}", root.join("store.git").display());
        git_in(
            &root,
            &[
                "clone",
                "-q",
                "--no-checkout",
                "--filter=blob:none",
                &url,
                "host",
            ],
        );
        git_in(&root.join("host"), &["config", "log.follow", "true"]);
        let home = Home {
            root: root.join("host"),
        };
        let doc = Doc {
            name: "plan".to_string(),
            path: home.root.join("projects/myapp/docs/plan.md"),
            meta: BTreeMap::new(),
        };
        let history = history(&home, &doc).unwrap();
        assert_eq!(history.revisions, 1);
        assert_eq!(history.first_machine.as_deref(), Some("west"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_doc_path_takes_the_spelling_on_disk() {
        let dir = std::env::temp_dir().join(format!(
            "a3t-spelling-{}-{}",
            std::process::id(),
            crate::comments::new_id()
        ));
        std::fs::create_dir_all(dir.join("spec")).unwrap();
        std::fs::write(dir.join("plan.md"), "x").unwrap();
        std::fs::write(dir.join("spec/index.md"), "x").unwrap();
        assert_eq!(
            stored_spelling(&dir, &dir.join("PLAN.md")),
            dir.join("plan.md")
        );
        assert_eq!(
            stored_spelling(&dir, &dir.join("Spec/INDEX.md")),
            dir.join("spec/index.md")
        );
        assert_eq!(
            stored_spelling(&dir, &dir.join("plan.md")),
            dir.join("plan.md")
        );
        assert_eq!(
            stored_spelling(&dir, &dir.join("gone.md")),
            dir.join("gone.md")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_doc_asked_with_another_project_case_takes_the_spelling_on_disk() {
        let root = std::env::temp_dir().join(format!(
            "a3t-project-spelling-{}-{}",
            std::process::id(),
            crate::comments::new_id()
        ));
        let docs = root.join("projects/myapp/docs");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(docs.join("plan.md"), "x").unwrap();
        let home = Home { root: root.clone() };
        let asked = home.project("MYAPP").join("docs/PLAN.md");
        assert_eq!(stored_path(&home, &asked), docs.join("plan.md"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_route_comes_from_a_web_path_or_a_full_address() {
        let doc = |project: Option<&str>, name: &str| Route::Doc {
            project: project.map(str::to_string),
            name: name.to_string(),
        };
        for (input, route) in [
            ("/p/myapp/docs/plan", doc(Some("myapp"), "plan")),
            (
                "https://a3t.example/p/myapp/docs/plan",
                doc(Some("myapp"), "plan"),
            ),
            (
                "http://a3t.example:8443/p/myapp/docs/plan/",
                doc(Some("myapp"), "plan"),
            ),
            (
                "/p/myapp/docs/plan#c-20261204T090000000-a",
                doc(Some("myapp"), "plan"),
            ),
            ("/p/myapp/docs/plan?x=1#top", doc(Some("myapp"), "plan")),
            (
                "  /u/docs/ui-feedback#a3t_comments\n",
                doc(None, "ui-feedback"),
            ),
            ("/u/docs/ui-feedback#a3t_comments", doc(None, "ui-feedback")),
            ("/u/docs/plan?source=https://example.org", doc(None, "plan")),
            ("/p/myapp/docs/plan#see=ftp://x", doc(Some("myapp"), "plan")),
            (
                "https://a3t.example/p/myapp/docs/plan?next=ftp://x/y",
                doc(Some("myapp"), "plan"),
            ),
            (
                "https://a3t.example/p/myapp/sheets/runs?tab=results",
                Route::Sheet {
                    project: "myapp".to_string(),
                    name: "runs".to_string(),
                },
            ),
            ("/p/myapp", Route::Project("myapp".to_string())),
            ("/", Route::Home),
            ("https://a3t.example", Route::Home),
            ("https://a3t.example?next=/p/myapp/docs/plan", Route::Home),
            ("https://a3t.example#/p/myapp/docs/plan", Route::Home),
            ("/search?q=x", Route::Search),
            ("/ui-feedback", Route::UiFeedback),
        ] {
            assert_eq!(Route::parse(input).ok(), Some(route), "{input}");
        }
    }

    #[test]
    fn a_route_path_is_its_canonical_web_path() {
        for path in [
            "/",
            "/search",
            "/ui-feedback",
            "/p/myapp",
            "/u/docs/plan",
            "/p/myapp/docs/plan",
            "/p/myapp/sheets/runs",
        ] {
            assert_eq!(Route::parse(path).unwrap().path(), path);
        }
    }

    #[test]
    fn a_route_that_could_leave_the_store_or_names_no_page_is_refused() {
        for input in [
            "",
            "plan",
            "p/myapp/docs/plan",
            "a3t.example/p/myapp/docs/plan",
            "/p/myapp/../x",
            "/p/myapp/docs/..",
            "/p/../docs/plan",
            "/p//docs/plan",
            "/p/myapp/docs/plan//",
            "/p/myapp/docs/%2e%2e",
            "/p/myapp/docs/a\\b",
            "/p/.git/docs/plan",
            "/p/myapp/pages/site",
            "/p/myapp/docs",
            "/p/myapp/docs/plan/extra",
            "/u/sheets/runs",
            "ftp://a3t.example/p/myapp/docs/plan",
            "file:///etc/passwd",
        ] {
            let refused = Route::parse(input);
            assert!(refused.is_err(), "{input:?}: {refused:?}");
            assert!(!refused.unwrap_err().to_string().is_empty());
        }
        let parent = Route::parse("/p/myapp/../x").unwrap_err().to_string();
        assert!(parent.contains("\"..\""), "{parent}");
    }

    #[test]
    fn set_status_if_in_review_handles_crlf_and_single_quotes() {
        let root =
            std::env::temp_dir().join(format!("a3t-docs-status-{}", crate::fs_util::unique_tag()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("index.md");
        std::fs::write(
            &path,
            "---\r\ntitle: 'Plan'\r\nstatus: 'draft'\r\n---\r\nBody\r\n",
        )
        .unwrap();
        let doc = Doc {
            name: "plan".to_string(),
            path: path.clone(),
            meta: BTreeMap::new(),
        };
        assert!(set_status_if_in_review(&doc, "approved").unwrap());
        let after = std::fs::read_to_string(&path).unwrap();
        assert!(after.contains("status: approved"), "got: {after:?}");
        assert!(after.contains("\r\nBody\r\n"), "got: {after:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn callout_highlights_code_blocks_and_slugs_headings() {
        let doc = Doc {
            name: "plan".to_string(),
            path: PathBuf::from("/tmp/plan/index.md"),
            meta: BTreeMap::new(),
        };
        let md =
            "> [!NOTE]\n> Watch out.\n>\n> ### Inner Heading\n>\n> ```rust\n> let x = 1;\n> ```\n";
        let rendered = render_rich(md, "/p/myapp/docs", &doc);
        assert!(
            rendered.html.contains("callout-note"),
            "missing callout wrapper: {}",
            rendered.html
        );
        assert!(
            rendered.html.contains("id=\"inner-heading\""),
            "missing heading slug in callout: {}",
            rendered.html
        );
        assert!(
            rendered.html.contains("code-block"),
            "missing highlighted code block in callout: {}",
            rendered.html
        );
        assert!(
            rendered.headings.iter().any(|h| h.id == "inner-heading"),
            "missing callout heading in toc: {:?}",
            rendered.headings
        );

        let spaced = render_rich(
            ">  [!NOTE]\n>\n> Body after blank line.\n",
            "/p/myapp/docs",
            &doc,
        );
        assert!(spaced.html.contains("callout-note"), "{}", spaced.html);
        assert!(
            !spaced.html.contains("<p></p>"),
            "unexpected empty paragraph: {}",
            spaced.html
        );
    }

    #[test]
    fn callout_keeps_footnote_numbering_reserves_heading_ids_and_bounds_depth() {
        let doc = Doc {
            name: "plan".to_string(),
            path: PathBuf::from("/tmp/plan/index.md"),
            meta: BTreeMap::new(),
        };

        // Footnote numbering stays in the document-wide stream.
        let footnotes =
            "Intro[^a]\n\n> [!NOTE]\n> Body[^b]\n\n[^a]: Intro note.\n[^b]: Body note.\n";
        let rendered = render_rich(footnotes, "/p/myapp/docs", &doc);
        assert!(rendered.html.contains("callout-note"), "{}", rendered.html);
        assert!(
            rendered.html.contains("<a href=\"#b\">2</a>"),
            "callout footnote should be numbered 2, got: {}",
            rendered.html
        );

        // Generated heading IDs are reserved so later headings never collide.
        let headings_md = "# Topic\n\n> [!NOTE]\n> ## Topic\n\n## Topic-2\n";
        let rendered = render_rich(headings_md, "/p/myapp/docs", &doc);
        let ids: Vec<&str> = rendered.headings.iter().map(|h| h.id.as_str()).collect();
        let unique: std::collections::BTreeSet<&str> = ids.iter().copied().collect();
        assert_eq!(ids.len(), 3, "ids: {ids:?}");
        assert_eq!(unique.len(), 3, "duplicate heading ids: {ids:?}");

        // Deeply nested callouts stay bounded without overflowing the stack.
        let mut deep = String::new();
        for level in 1..=128 {
            deep.push_str(&"> ".repeat(level));
            deep.push_str("[!NOTE]\n");
        }
        deep.push_str(&"> ".repeat(128));
        deep.push_str("Leaf text.\n");
        let rendered = render_rich(&deep, "/p/myapp/docs", &doc);
        assert!(rendered.html.contains("Leaf text."), "{}", rendered.html);
    }

    #[test]
    fn find_returns_error_on_unreadable_index() {
        use std::os::unix::fs::PermissionsExt;
        let root = std::env::temp_dir().join(format!(
            "a3t-docs-find-err-{}",
            crate::fs_util::unique_tag()
        ));
        let home = Home { root: root.clone() };
        let index = root.join("projects/myapp/docs/plan/index.md");
        std::fs::create_dir_all(index.parent().unwrap()).unwrap();
        std::fs::write(&index, "---\ntitle: Plan\n---\n").unwrap();
        std::fs::set_permissions(&index, std::fs::Permissions::from_mode(0o000)).unwrap();

        let res = find(&home, Scope::Project("myapp"), "plan");
        let _ = std::fs::set_permissions(&index, std::fs::Permissions::from_mode(0o644));
        let _ = std::fs::remove_dir_all(&root);
        assert!(res.is_err(), "unreadable index.md must return an error");
    }

    #[test]
    fn doc_folder_key_aggregates_doc_trees_and_skips_other_paths() {
        assert_eq!(
            doc_folder_key("projects/alpha/docs/plan/index.md"),
            Some("projects/alpha/docs/plan")
        );
        assert_eq!(
            doc_folder_key("projects/alpha/docs/plan/.comments/c1.json"),
            Some("projects/alpha/docs/plan")
        );
        assert_eq!(
            doc_folder_key("user/docs/notes/files/diagram.png"),
            Some("user/docs/notes")
        );
        assert_eq!(doc_folder_key("user/docs/notes"), Some("user/docs/notes"));
        assert_eq!(doc_folder_key("user/docs/"), None);
        assert_eq!(doc_folder_key("user/AGENTS.md"), None);
        assert_eq!(doc_folder_key("projects/alpha/pages/demo/index.html"), None);
        assert_eq!(doc_folder_key("projects//docs/plan/index.md"), None);
        assert_eq!(doc_folder_key("projects/alpha/docs/"), None);
    }

    #[test]
    fn commit_times_aggregates_max_timestamp_per_doc_folder() {
        let root = std::env::temp_dir().join(format!(
            "a3t-docs-commit-times-{}",
            crate::fs_util::unique_tag()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let run = |args: &[&str], date: Option<&str>| {
            let mut cmd = std::process::Command::new("git");
            cmd.arg("-C")
                .arg(&root)
                .args(args)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .env_remove("GIT_INDEX_FILE");
            if let Some(d) = date {
                cmd.env("GIT_AUTHOR_DATE", d).env("GIT_COMMITTER_DATE", d);
            }
            let out = cmd.output().unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
        };
        run(&["init"], None);

        let plan = root.join("projects/alpha/docs/plan/index.md");
        let comment = root.join("projects/alpha/docs/plan/comments/c1.json");
        let notes = root.join("user/docs/notes/index.md");
        let page = root.join("projects/alpha/pages/demo/index.html");
        std::fs::create_dir_all(comment.parent().unwrap()).unwrap();
        std::fs::create_dir_all(notes.parent().unwrap()).unwrap();
        std::fs::create_dir_all(page.parent().unwrap()).unwrap();

        std::fs::write(&plan, "# Plan\n").unwrap();
        std::fs::write(&notes, "# Notes\n").unwrap();
        std::fs::write(&page, "<h1>Demo</h1>\n").unwrap();
        run(&["add", "projects", "user"], None);
        run(&["commit", "-m", "initial"], Some("1700000100 +0000"));

        std::fs::write(&comment, "{}\n").unwrap();
        run(&["add", "projects"], None);
        run(&["commit", "-m", "comment"], Some("1700000500 +0000"));

        let home = Home { root: root.clone() };
        let times = commit_times(&home).unwrap();
        assert_eq!(times.len(), 2, "only doc folders should be keys: {times:?}");
        assert_eq!(times.get("projects/alpha/docs/plan"), Some(&1_700_000_500));
        assert_eq!(times.get("user/docs/notes"), Some(&1_700_000_100));

        let plan_doc = find(&home, Scope::Project("alpha"), "plan").unwrap();
        let notes_doc = find(&home, Scope::User, "notes").unwrap();
        assert_eq!(changed_at(&home, &plan_doc, &times), 1_700_000_500);
        assert_eq!(changed_at(&home, &notes_doc, &times), 1_700_000_100);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn markdown_link_cache_parses_and_reuses_outside_lock() {
        let root = std::env::temp_dir().join(format!(
            "a3t-docs-link-cache-{}",
            crate::fs_util::unique_tag()
        ));
        let index = root.join("user/docs/source/index.md");
        std::fs::create_dir_all(index.parent().unwrap()).unwrap();
        std::fs::write(&index, "See [other](other.md) and ![pic](pic.png).\n").unwrap();
        let doc = Doc {
            name: "source".into(),
            path: index.clone(),
            meta: BTreeMap::new(),
        };
        let mut cache = MarkdownLinkCache::default();
        let id = MarkdownLinkCache::identity(&doc).unwrap();
        assert!(cache.get(&doc.path, id).is_none());

        let parsed = MarkdownLinkCache::parse(&doc).unwrap();
        cache.insert(doc.path.clone(), parsed);
        let hit = cache.get(&doc.path, id).expect("cache hit");
        let resolved = hit.resolve(&doc, "/u/docs");
        assert!(
            resolved.iter().any(|u| u == "/u/docs/other"),
            "{resolved:?}"
        );
        assert!(
            resolved.iter().any(|u| u == "/u/docs/source/files/pic.png"),
            "{resolved:?}"
        );

        std::fs::write(&index, "Updated link [next](next.md) with longer text.\n").unwrap();
        let new_id = MarkdownLinkCache::identity(&doc).unwrap();
        assert_ne!(id, new_id);
        assert!(cache.get(&doc.path, new_id).is_none());

        let symlink_path = root.join("user/docs/linked/index.md");
        std::fs::create_dir_all(symlink_path.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&index, &symlink_path).unwrap();
        let linked = Doc {
            name: "linked".into(),
            path: symlink_path,
            meta: BTreeMap::new(),
        };
        assert!(MarkdownLinkCache::identity(&linked).is_err());
        assert!(MarkdownLinkCache::parse(&linked).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }
}
