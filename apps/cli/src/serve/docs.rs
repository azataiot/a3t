use super::inspector::FilePreview;
use super::pages::{MERMAID, content_type, pages_origin};
use super::{
    App, Shared, blocking, fail, home_crumb, project_crumb, query_value, render, same_origin, shown,
};
use crate::view::{self, Ago, Chip, Crumb, Layout, MetaField, RoundView, Row, ThreadView};
use a3t_core::docs::Scope;
use a3t_core::{Home, comments, datasets, diff, docs, pages, provenance, sheets};
use askama::Template;
use axum::extract::{Form, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

struct Entry {
    doc: docs::Doc,
    project: Option<String>,
    at: i64,
    threads: Vec<comments::Thread>,
}

impl Entry {
    fn href(&self) -> String {
        match &self.project {
            Some(p) => format!("/p/{p}/docs/{}", self.doc.name),
            None => format!("/u/docs/{}", self.doc.name),
        }
    }

    fn meta(&self, key: &str) -> &str {
        self.doc.meta.get(key).map(|v| v.trim()).unwrap_or("")
    }

    fn open(&self) -> usize {
        self.threads.iter().filter(|t| t.is_open()).count()
    }

    fn waiting(&self) -> usize {
        self.threads.iter().filter(|t| t.waits_on_owner()).count()
    }

    fn awaits_approval(&self) -> bool {
        self.meta("status").trim() == "awaiting_approval"
    }

    fn needs_owner(&self) -> bool {
        self.awaits_approval() || self.waiting() > 0
    }

    fn row(&self, now: i64, context: Option<String>, needs: bool) -> Row {
        let (reason, reason_kind) = match (needs, self.waiting()) {
            (false, _) => (None, ""),
            (true, 0) => (Some("awaiting approval".to_string()), "approval"),
            (true, 1) => (Some("agent waits on you".to_string()), "agent"),
            (true, n) => (Some(format!("{n} agent threads wait on you")), "agent"),
        };
        Row {
            href: self.href(),
            title: self.doc.title(),
            kind: view::kind(self.meta("type")),
            status: view::doc_badge(self.meta("status")),
            context,
            reason,
            reason_kind,
            linked: false,
            disposition: Some(self.meta("disposition").to_string()).filter(|d| !d.is_empty()),
            open: self.open(),
            when: view::ago(now, self.at),
            at: self.at,
        }
    }

    fn context(&self) -> String {
        match &self.project {
            Some(p) => p.clone(),
            None => "your docs".to_string(),
        }
    }
}

fn entries(
    home: &Home,
    list: Vec<docs::Doc>,
    project: Option<&str>,
    times: &HashMap<String, i64>,
    unread: &mut Vec<String>,
) -> Vec<Entry> {
    list.into_iter()
        .map(|doc| {
            let threads = threads_of(&doc, unread);
            let at = docs::changed_at(home, &doc, times);
            Entry {
                doc,
                project: project.map(str::to_string),
                at,
                threads,
            }
        })
        .collect()
}

fn listed<T>(
    listing: a3t_core::Result<docs::Listed<T>>,
    label: &str,
    unread: &mut Vec<String>,
) -> Vec<T> {
    match listing {
        Ok(listing) => {
            unread.extend(listing.unreadable);
            listing.items
        }
        Err(e) => {
            unread.push(format!("{label}: {e}"));
            Vec::new()
        }
    }
}

fn threads_of(doc: &docs::Doc, unread: &mut Vec<String>) -> Vec<comments::Thread> {
    loaded_of(doc, unread).threads
}

fn loaded_of(doc: &docs::Doc, unread: &mut Vec<String>) -> comments::Loaded {
    match comments::load(&doc.comments_dir()) {
        Ok(mut loaded) => {
            unread.append(&mut loaded.unreadable);
            loaded
        }
        Err(e) => {
            unread.push(format!("comments of {}: {e}", doc.name));
            comments::Loaded::default()
        }
    }
}

fn in_store(home: &Home, unread: Vec<String>) -> Vec<String> {
    unread.iter().map(|u| shown(home, u)).collect()
}

fn newest_first(list: &mut [Entry]) {
    list.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.doc.name.cmp(&b.doc.name)));
}

struct ProjectCard {
    name: String,
    docs: usize,
    open: usize,
    when: Option<Ago>,
}

#[derive(Template)]
#[template(path = "index.html")]
struct IndexPage {
    layout: Layout,
    needs: Vec<Row>,
    needs_filters: bool,
    recent: Vec<Row>,
    projects: Vec<ProjectCard>,
    user_docs: Vec<Row>,
    doc_total: usize,
    empty_store: bool,
    unread: Vec<String>,
}

const RECENT: usize = 10;

pub(super) async fn index(State(app): Shared) -> Response {
    blocking(move || render_index(&app)).await
}

fn render_index(app: &App) -> Response {
    let projects = match docs::projects(&app.home) {
        Ok(projects) => projects,
        Err(e) => return app.fail(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    let now = view::now();
    let mut all = Vec::new();
    let mut cards = Vec::new();
    let mut unread = Vec::new();
    let times = app.commit_times(&mut unread);
    for p in docs::unservable_projects(&app.home).unwrap_or_default() {
        unread.push(format!(
            "project {p:?}: a project name with characters other than letters, digits, `.`, `_` and `-` has no page"
        ));
    }
    let user_list = listed(docs::docs(&app.home, Scope::User), "your docs", &mut unread);
    let mut user = entries(&app.home, user_list, None, &times, &mut unread);
    for p in &projects {
        let list = listed(
            docs::docs(&app.home, Scope::Project(p)),
            &format!("project {p}"),
            &mut unread,
        );
        let list = entries(&app.home, list, Some(p), &times, &mut unread);
        let linked: Vec<&Entry> = user
            .iter()
            .filter(|e| docs::linked_projects(&e.doc).contains(p))
            .collect();
        let shown = || list.iter().chain(linked.iter().copied());
        cards.push(ProjectCard {
            name: p.clone(),
            docs: shown().count(),
            open: shown().map(Entry::open).sum(),
            when: shown().map(|e| e.at).max().map(|t| view::ago(now, t)),
        });
        all.extend(list);
    }
    newest_first(&mut user);
    let user_docs = user
        .iter()
        .map(|e| {
            let linked = docs::linked_projects(&e.doc);
            e.row(now, (!linked.is_empty()).then(|| linked.join(", ")), false)
        })
        .collect();
    all.extend(user);
    newest_first(&mut all);
    let needs: Vec<Row> = all
        .iter()
        .filter(|e| e.needs_owner())
        .map(|e| e.row(now, Some(e.context()), true))
        .collect();
    let has_approval = needs.iter().any(|r| r.reason_kind == "approval");
    let has_agent = needs.iter().any(|r| r.reason_kind == "agent");
    let needs_filters = has_approval && has_agent;
    let recent = all
        .iter()
        .take(RECENT)
        .map(|e| e.row(now, Some(e.context()), false))
        .collect();
    render(IndexPage {
        layout: Layout::new("Inbox", vec![Crumb::here("a3t")]).with_badge(needs.len()),
        needs,
        needs_filters,
        recent,
        empty_store: all.is_empty() && cards.is_empty() && unread.is_empty(),
        doc_total: all.len(),
        projects: cards,
        user_docs,
        unread: in_store(&app.home, unread),
    })
}

struct DatasetRow {
    name: String,
    repo: String,
    revision: String,
    when: Option<Ago>,
}

#[derive(Template)]
#[template(path = "project.html")]
struct ProjectPage {
    layout: Layout,
    name: String,
    doc_total: usize,
    open: usize,
    type_chips: Vec<Chip>,
    status_chips: Vec<Chip>,
    disposition_chips: Vec<Chip>,
    filtered: bool,
    docs: Vec<Row>,
    sheets: Vec<sheets::Sheet>,
    pages: Vec<pages::Page>,
    pages_base: String,
    datasets: Vec<DatasetRow>,
    secret_names: Vec<String>,
    docs_unread: bool,
    unread: Vec<String>,
}

// The status filter opens on the active docs, so its "any" chip needs a
// value of its own and the plain link means "active".
const ACTIVE: &str = "active";
const ANY: &str = "any";

fn chips(list: &[Entry], filter: &HashMap<String, String>, key: &str) -> Vec<Chip> {
    let grouped = key == "status";
    let mut values: Vec<&str> = list
        .iter()
        .map(|e| e.meta(key))
        .filter(|v| !v.is_empty() && !(grouped && docs::same_value(v, ACTIVE)))
        .collect();
    values.sort_unstable_by_key(|v| v.to_ascii_lowercase());
    values.dedup_by(|a, b| docs::same_value(a, b));
    let hides = grouped && list.iter().any(|e| e.doc.is_finished());
    // A disposition can hide its docs, so one value in use is enough for chips.
    let needed = if key == "disposition" { 1 } else { 2 };
    if values.len() < needed && !filter.contains_key(key) && !hides {
        return Vec::new();
    }
    let chosen = filter.get(key).map(String::as_str);
    let mut out = if grouped {
        vec![
            Chip {
                label: ANY.to_string(),
                href: with_value(filter, key, ANY),
                on: chosen == Some(ANY),
            },
            Chip {
                label: ACTIVE.to_string(),
                href: other_filter(filter, key),
                on: chosen == Some(ACTIVE)
                    || chosen.is_none() && !filter.contains_key("disposition"),
            },
        ]
    } else {
        vec![Chip {
            label: ANY.to_string(),
            href: other_filter(filter, key),
            on: chosen.is_none(),
        }]
    };
    out.extend(values.into_iter().map(|v| Chip {
        label: v.replace('_', " "),
        href: with_value(filter, key, v),
        on: chosen.is_some_and(|c| docs::same_value(c, v)),
    }));
    out
}

fn with_value(filter: &HashMap<String, String>, key: &str, value: &str) -> String {
    let mut href = other_filter(filter, key);
    href.push_str(if href == "?" { "" } else { "&" });
    href.push_str(&format!("{key}={}", query_value(value)));
    href
}

fn shows(entry: &Entry, filter: &HashMap<String, String>) -> bool {
    let same = |key: &str| {
        filter
            .get(key)
            .is_none_or(|want| docs::same_value(entry.meta(key), want))
    };
    let status = entry.meta("status");
    // A chosen disposition shows its docs, finished or not, as in `az search`.
    let status_shown = match filter.get("status").map(String::as_str) {
        None if filter.contains_key("disposition") => true,
        None | Some(ACTIVE) => !entry.doc.is_finished(),
        Some(ANY) => true,
        Some(want) => docs::same_value(status, want),
    };
    same("type") && same("disposition") && status_shown
}

// A chip changes one filter and keeps the other.
fn other_filter(filter: &HashMap<String, String>, key: &str) -> String {
    let keep: Vec<String> = ["type", "status", "disposition"]
        .iter()
        .filter(|k| **k != key)
        .filter_map(|k| filter.get(*k).map(|v| format!("{k}={}", query_value(v))))
        .collect();
    format!("?{}", keep.join("&"))
}

pub(super) async fn project(
    State(app): Shared,
    Path(project): Path<String>,
    Query(filter): Query<HashMap<String, String>>,
) -> Response {
    blocking(move || render_project(&app, project, filter)).await
}

fn render_project(app: &App, project: String, filter: HashMap<String, String>) -> Response {
    let listing = match docs::docs(&app.home, Scope::Project(&project)) {
        Ok(listing) => listing,
        Err(e) => return app.fail_error(&e),
    };
    let now = view::now();
    let mut unread = listing.unreadable;
    let list = listing.items;
    let times = app.commit_times(&mut unread);
    let own = entries(&app.home, list, Some(&project), &times, &mut unread);
    // An unreadable user doc cannot say which projects it links, so every
    // project page names it.
    let linked_list = listed(docs::docs(&app.home, Scope::User), "your docs", &mut unread)
        .into_iter()
        .filter(|d| docs::linked_projects(d).contains(&project))
        .collect();
    let linked = entries(&app.home, linked_list, None, &times, &mut unread);
    let doc_total = own.len() + linked.len();
    let open = own.iter().chain(&linked).map(Entry::open).sum();
    let mut rows: Vec<(bool, Row)> = own
        .iter()
        .map(|e| (false, e))
        .chain(linked.iter().map(|e| (true, e)))
        .filter(|(_, e)| shows(e, &filter))
        .map(|(is_linked, e)| {
            let mut row = e.row(now, None, false);
            row.linked = is_linked;
            (e.open() > 0, row)
        })
        .collect();
    rows.sort_by(|(a_open, a), (b_open, b)| b_open.cmp(a_open).then(b.at.cmp(&a.at)));
    let all: Vec<Entry> = own.into_iter().chain(linked).collect();
    let docs_unread = !unread.is_empty();
    let sheets = listed(sheets::list(&app.home, &project), "sheets", &mut unread);
    let pages = listed(pages::list(&app.home, &project), "pages", &mut unread);
    let datasets = match datasets::list(&app.home, &project) {
        Ok(listing) => {
            unread.extend(listing.unreadable.iter().map(|n| format!("dataset {n}")));
            listing.datasets
        }
        Err(e) => {
            unread.push(format!("datasets: {e}"));
            Vec::new()
        }
    };
    let datasets = datasets
        .into_iter()
        .map(|d| DatasetRow {
            when: a3t_core::secrets::stamp::epoch(&d.pushed_at).map(|t| view::ago(now, t)),
            revision: d.revision[..d.revision.len().min(12)].to_string(),
            name: d.name,
            repo: d.repo,
        })
        .collect();
    let secret_names = match a3t_core::secrets::key_list::read(&app.home, &project) {
        Ok(list) => list.names,
        Err(e) => {
            unread.push(format!("secret names: {e}"));
            Vec::new()
        }
    };
    render(ProjectPage {
        layout: Layout::new(&project, vec![home_crumb(), Crumb::here(&project)]),
        secret_names,
        type_chips: chips(&all, &filter, "type"),
        status_chips: chips(&all, &filter, "status"),
        disposition_chips: chips(&all, &filter, "disposition"),
        filtered: !all.is_empty()
            && (filter.contains_key("type")
                || filter.contains_key("disposition")
                || filter.get("status").is_none_or(|s| s != ANY)),
        docs: rows.into_iter().map(|(_, r)| r).collect(),
        sheets,
        pages,
        pages_base: app
            .pages_host
            .as_deref()
            .map(pages_origin)
            .unwrap_or_default(),
        datasets,
        doc_total,
        open,
        name: project,
        docs_unread,
        unread: in_store(&app.home, unread),
    })
}

pub(super) async fn doc(
    State(app): Shared,
    Path((project, name)): Path<(String, String)>,
) -> Response {
    blocking(move || doc_page(&app, Scope::Project(&project), &name, None)).await
}

pub(super) async fn user_doc(State(app): Shared, Path(name): Path<String>) -> Response {
    blocking(move || doc_page(&app, Scope::User, &name, None)).await
}

pub(super) async fn doc_asset(
    State(app): Shared,
    Path((project, name, asset)): Path<(String, String, String)>,
) -> Response {
    blocking(move || doc_file(&app, Scope::Project(&project), &name, &asset)).await
}

pub(super) async fn user_doc_asset(
    State(app): Shared,
    Path((name, asset)): Path<(String, String)>,
) -> Response {
    blocking(move || doc_file(&app, Scope::User, &name, &asset)).await
}

// Every file of a doc folder runs in a sandbox, so its scripts never reach
// the origin of the web view. An SVG can carry a script too. An HTML view
// may run its own scripts there. Any other file is a download.
fn doc_file(app: &App, scope: Scope, name: &str, asset: &str) -> Response {
    use axum::http::header;
    let (len, body) = match docs::find(&app.home, scope, name)
        .and_then(|doc| docs::asset(&doc, asset))
        .and_then(|path| super::stream_file(&path))
    {
        Ok(file) => file,
        Err(e) => return app.fail_error(&e),
    };
    let kind = content_type(asset);
    let csp = if kind.starts_with("text/html") {
        "sandbox allow-scripts allow-forms allow-popups"
    } else {
        "sandbox"
    };
    let mut response = (
        [
            (header::CONTENT_TYPE, kind.to_string()),
            (header::CONTENT_LENGTH, len.to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
            (header::CONTENT_SECURITY_POLICY, csp.to_string()),
        ],
        body,
    )
        .into_response();
    if !kind.starts_with("text/html") && !docs::is_image(asset) {
        response.headers_mut().insert(
            header::CONTENT_DISPOSITION,
            axum::http::HeaderValue::from_static("attachment"),
        );
    }
    response
}

// A file name can hold a space, `#` or `?`, so each byte outside the
// unreserved set is escaped. The slashes between folders stay.
pub(super) fn href_path(rel: &str) -> String {
    rel.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

struct RevisionLink {
    commit: String,
    short: String,
    when: Ago,
}

struct FileLink {
    name: String,
    href: String,
}

struct DataLink {
    name: String,
    href: Option<String>,
}

struct ProjectLink {
    name: String,
    known: bool,
}

#[derive(Template)]
#[template(path = "doc.html")]
struct DocPage {
    finished: bool,
    layout: Layout,
    title: String,
    kind: view::Kind,
    status: Option<view::Badge>,
    when: Option<Ago>,
    imported_from: Option<String>,
    sent: bool,
    doc_url: String,
    send_url: String,
    reply_url: String,
    question_url: String,
    ui_queue: bool,
    diff_url: String,
    rev_url: String,
    blob: String,
    projects: Vec<ProjectLink>,
    meta_fields: Vec<MetaField>,
    handoff: Option<view::Handoff>,
    open: usize,
    unanswered_questions: usize,
    first_question: Option<String>,
    has_questions: bool,
    headings: Vec<docs::Heading>,
    preview: Option<FilePreview>,
    revisions: Vec<RevisionLink>,
    rounds: Vec<RoundView>,
    latest_diff_blob: String,
    latest_diff_round: usize,
    diff_added: usize,
    diff_removed: usize,
    html: String,
    has_heading: bool,
    has_mermaid: bool,
    mermaid: &'static str,
    pierre: Option<&'static str>,
    inspector_script_href: &'static str,
    doc_script_href: &'static str,
    threads: Vec<ThreadView>,
    files: Vec<FileLink>,
    datasets: Vec<DataLink>,
    sync_failed: bool,
    comment_id: String,
    unread: Vec<String>,
}

pub(super) fn doc_page(app: &App, scope: Scope, name: &str, asset: Option<&str>) -> Response {
    let found = match docs::find(&app.home, scope, name) {
        Ok(found) => found,
        Err(e) => return app.fail_error(&e),
    };
    let preview = match asset
        .map(|rel| FilePreview::read(&found, rel, &scope))
        .transpose()
    {
        Ok(preview) => preview,
        Err(e) => return app.fail_error(&e),
    };
    let text = match docs::read(&found) {
        Ok(text) => text,
        Err(e) => return app.fail(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    let now = view::now();
    let mut unread = Vec::new();
    let times = app.commit_times(&mut unread);
    let loaded = loaded_of(&found, &mut unread);
    let sent = comments::open_round(&loaded).is_some();
    let mut threads = loaded.threads;
    threads.sort_by_key(|t| !t.is_open());
    let open = threads.iter().filter(|t| t.is_open()).count();
    let title = found.title();
    let doc_url = format!("{}/{}", scope.web_path(), found.name);
    let send_url = format!("{doc_url}/send");
    let reply_url = format!("{doc_url}/reply");
    let question_url = format!("{doc_url}/question");
    let diff_url = format!("{doc_url}/diff");
    let rev_url = format!("{doc_url}/rev");
    let blob = docs::blob(&app.home, &found).unwrap_or_default();

    // A user doc names its projects. A name with no project folder stays
    // plain text, so the page never links to a project that does not exist.
    let (crumbs, projects) = match scope {
        Scope::Project(p) => (
            vec![home_crumb(), project_crumb(p), Crumb::here(&title)],
            Vec::new(),
        ),
        Scope::User => {
            let known = docs::projects(&app.home).unwrap_or_else(|e| {
                unread.push(format!("the project list: {e}"));
                Vec::new()
            });
            let links = docs::linked_projects(&found)
                .into_iter()
                .map(|p| ProjectLink {
                    known: known.contains(&p),
                    name: p,
                })
                .collect();
            (
                vec![
                    home_crumb(),
                    Crumb::link("your docs", "/#yours".to_string()),
                    Crumb::here(&title),
                ],
                links,
            )
        }
    };

    let rendered = docs::render_rich(&text, &scope.web_path(), &found);
    let unanswered_questions = rendered
        .questions
        .iter()
        .filter(|q| !loaded.questions.iter().any(|a| a.question == q.key))
        .count();
    let html = docs::render_questions_into_html(
        &rendered.html,
        &rendered.questions,
        &loaded.questions,
        &question_url,
    );

    let rounds: Vec<RoundView> = loaded
        .rounds
        .iter()
        .enumerate()
        .map(|(idx, r)| view::round_view(now, idx + 1, r))
        .collect();

    let mut latest_diff_blob = String::new();
    let mut latest_diff_round = 0;
    let mut diff_added = 0;
    let mut diff_removed = 0;
    if let Some(prev) = rounds
        .iter()
        .rev()
        .find(|r| !r.blob.is_empty() && r.blob != blob)
        && let Ok(old_text) = docs::read_blob(&app.home, &prev.blob)
    {
        let stats = diff::stats(&old_text, &text);
        if stats.changed() {
            latest_diff_blob = prev.blob.clone();
            latest_diff_round = prev.number;
            diff_added = stats.added;
            diff_removed = stats.removed;
        }
    }

    let mut meta_fields: Vec<MetaField> = view::path_row(&app.home.root, &found.path)
        .into_iter()
        .collect();
    let handoff = match provenance::latest(&found.provenance_dir()) {
        Ok(records) => {
            unread.extend(records.unreadable);
            records.latest.map(|record| {
                let on_disk = docs::content_id(&app.home, &found).unwrap_or_default();
                view::handoff(&record, &on_disk)
            })
        }
        Err(e) => {
            unread.push(format!("the hand-off records: {e}"));
            None
        }
    };
    if let Some(h) = &handoff {
        meta_fields.extend(h.rows());
    }
    let revisions = match docs::history(&app.home, &found) {
        Ok(history) => {
            meta_fields.extend(view::history_rows(
                &history,
                found.meta.contains_key("imported_from"),
            ));
            history
                .commits
                .into_iter()
                .map(|(commit, at)| RevisionLink {
                    short: commit.chars().take(8).collect(),
                    commit,
                    when: view::ago(now, at),
                })
                .collect()
        }
        Err(e) => {
            unread.push(format!("the history of the doc: {e}"));
            Vec::new()
        }
    };
    meta_fields.extend(found.meta.iter().map(|(k, v)| MetaField::new(k, v.clone())));

    let files = docs::files(&found)
        .unwrap_or_else(|e| {
            unread.push(format!("the files of the doc: {e}"));
            Vec::new()
        })
        .into_iter()
        .map(|rel| FileLink {
            href: format!("{doc_url}/preview/{}", href_path(&rel)),
            name: rel,
        })
        .collect();
    // Datasets belong to a project, so a user doc names them as plain text.
    let datasets = docs::datasets(&found)
        .into_iter()
        .map(|name| DataLink {
            href: match scope {
                Scope::Project(p) => Some(format!("/p/{p}#data-{name}")),
                Scope::User => None,
            },
            name,
        })
        .collect();

    let meta = |key: &str| found.meta.get(key).map(String::as_str).unwrap_or("");
    let (stored_project, stored_name) = docs::stored_names(&app.home, &found);
    let prompt = view::doc_prompt(&title, stored_project.as_deref(), &stored_name);
    let page_title = preview
        .as_ref()
        .map_or_else(|| title.clone(), |file| format!("{} · {title}", file.path));
    render(DocPage {
        finished: found.is_finished(),
        layout: Layout::new(&page_title, crumbs).with_agent_prompt(prompt),
        kind: view::kind(meta("type")),
        status: view::doc_badge(meta("status")),
        when: Some(view::ago(now, docs::changed_at(&app.home, &found, &times))),
        sent,
        doc_url,
        send_url,
        reply_url,
        question_url,
        ui_queue: matches!(scope, Scope::User) && a3t_core::ui_feedback::is_queue(&found),
        diff_url,
        rev_url,
        blob,
        imported_from: found
            .meta
            .get("imported_from")
            .and_then(|from| from.split_once(':'))
            .map(|(tool, _)| tool.to_string()),
        projects,
        meta_fields,
        handoff,
        open,
        unanswered_questions,
        first_question: docs::next_question(&rendered.questions, &loaded.questions, None)
            .map(|q| q.key.clone()),
        has_questions: !rendered.questions.is_empty(),
        preview,
        revisions,
        headings: rendered.headings,
        rounds,
        latest_diff_blob,
        latest_diff_round,
        diff_added,
        diff_removed,
        has_heading: html.trim_start().starts_with("<h1"),
        has_mermaid: html.contains("language-mermaid"),
        mermaid: MERMAID,
        pierre: html
            .contains(" data-pierre-patch><div class=\"code-head\">")
            .then_some(super::pages::PIERRE),
        inspector_script_href: &crate::assets::INSPECTOR_JS.href,
        doc_script_href: &crate::assets::DOC_JS.href,
        html,
        threads: threads
            .iter()
            .map(|t| view::thread_view(now, &app.owner, t))
            .collect(),
        files,
        datasets,
        sync_failed: app.sync.failed_unsent(&app.home),
        comment_id: comments::new_id(),
        unread: in_store(&app.home, unread),
        title,
    })
}

#[derive(Deserialize)]
pub(super) struct DiffQuery {
    #[serde(default)]
    revision: String,
    #[serde(default)]
    from: String,
    #[serde(default)]
    mode: String,
}

#[derive(Serialize)]
struct DiffResponse {
    added: usize,
    removed: usize,
    mode: String,
    rendered: String,
    raw: String,
}

pub(super) async fn doc_diff(
    State(app): Shared,
    Path((project, name)): Path<(String, String)>,
    Query(query): Query<DiffQuery>,
) -> Response {
    blocking(move || serve_diff(&app, Scope::Project(&project), &name, &query)).await
}

pub(super) async fn user_doc_diff(
    State(app): Shared,
    Path(name): Path<String>,
    Query(query): Query<DiffQuery>,
) -> Response {
    blocking(move || serve_diff(&app, Scope::User, &name, &query)).await
}

fn serve_diff(app: &App, scope: Scope, name: &str, query: &DiffQuery) -> Response {
    let found = match docs::find(&app.home, scope, name) {
        Ok(found) => found,
        Err(e) => return app.fail_error(&e),
    };
    let old = if query.revision.is_empty() {
        let from = query.from.trim();
        let loaded = match comments::load(&found.comments_dir()) {
            Ok(loaded) => loaded,
            Err(e) => return app.fail(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
        };
        if !loaded.rounds.iter().any(|r| r.blob == from) {
            return app.fail(StatusCode::BAD_REQUEST, "no review round matches this blob");
        }
        docs::read_blob(&app.home, from)
    } else {
        docs::revision_text(&app.home, &found, &query.revision)
    };
    let current = match docs::read(&found) {
        Ok(text) => text,
        Err(e) => return app.fail(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()),
    };
    let old = match old {
        Ok(text) => text,
        Err(e) => return app.fail(StatusCode::BAD_REQUEST, &e.to_string()),
    };
    let computed = diff::diff_markdown(&old, &current, &scope.web_path(), &found);
    let mode = if query.mode == "raw" {
        "raw".to_string()
    } else {
        "rendered".to_string()
    };
    axum::Json(DiffResponse {
        added: computed.stats.added,
        removed: computed.stats.removed,
        mode,
        rendered: computed.rendered_html,
        raw: computed.raw_html,
    })
    .into_response()
}

#[derive(Serialize)]
struct RevResponse {
    blob: String,
    open: usize,
    sent: bool,
    round_count: usize,
}

pub(super) async fn doc_rev(
    State(app): Shared,
    Path((project, name)): Path<(String, String)>,
) -> Response {
    blocking(move || serve_rev(&app, Scope::Project(&project), &name)).await
}

pub(super) async fn user_doc_rev(State(app): Shared, Path(name): Path<String>) -> Response {
    blocking(move || serve_rev(&app, Scope::User, &name)).await
}

fn serve_rev(app: &App, scope: Scope, name: &str) -> Response {
    let found = match docs::find(&app.home, scope, name) {
        Ok(found) => found,
        Err(e) => return app.fail_error(&e),
    };
    let blob = docs::blob(&app.home, &found).unwrap_or_default();
    let loaded = comments::load(&found.comments_dir()).unwrap_or_default();
    let open = loaded.threads.iter().filter(|t| t.is_open()).count();
    let sent = comments::open_round(&loaded).is_some();
    axum::Json(RevResponse {
        blob,
        open,
        sent,
        round_count: loaded.rounds.len(),
    })
    .into_response()
}

#[derive(Template)]
#[template(path = "sheet.html")]
struct SheetPage {
    layout: Layout,
    name: String,
    title: String,
    tab: String,
    tabs: Vec<Chip>,
    head: Vec<view::Cell>,
    rows: Vec<Vec<view::Cell>>,
}

pub(super) async fn sheet(
    State(app): Shared,
    Path((project, name)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    blocking(move || render_sheet(&app, project, name, query)).await
}

fn render_sheet(
    app: &App,
    project: String,
    name: String,
    query: HashMap<String, String>,
) -> Response {
    let found = match sheets::find(&app.home, &project, &name) {
        Ok(found) => found,
        Err(e) => return app.fail_error(&e),
    };
    let (stored_project, stored_name) = sheets::stored_names(&app.home, &project, &name);
    let layout = Layout::new(
        &found.title,
        vec![
            home_crumb(),
            project_crumb(&project),
            Crumb::here(&found.title),
        ],
    )
    .with_agent_prompt(view::sheet_prompt(
        &found.title,
        &stored_project,
        &stored_name,
    ));
    let Some(tab) = query
        .get("tab")
        .cloned()
        .or_else(|| found.tabs.first().cloned())
    else {
        return render(SheetPage {
            layout,
            name,
            title: found.title,
            tab: String::new(),
            tabs: Vec::new(),
            head: Vec::new(),
            rows: Vec::new(),
        });
    };
    let csv = match sheets::read_tab(&app.home, &project, &name, &tab) {
        Ok(csv) => csv,
        Err(e) => return app.fail_error(&e),
    };
    let tabs = found
        .tabs
        .iter()
        .map(|t| Chip {
            label: t.clone(),
            href: format!("?tab={}", query_value(t)),
            on: *t == tab,
        })
        .collect();
    let (head, rows) = view::grid(sheets::parse_csv(&csv));
    render(SheetPage {
        layout,
        name,
        title: found.title,
        tab,
        tabs,
        head,
        rows,
    })
}

#[derive(Deserialize)]
pub(super) struct NewComment {
    #[serde(default)]
    id: String,
    #[serde(default)]
    quote: String,
    #[serde(default)]
    before: String,
    #[serde(default)]
    after: String,
    #[serde(default)]
    nth: Option<u32>,
    #[serde(default)]
    section: String,
    #[serde(default)]
    intent: String,
    body: String,
}

#[derive(Deserialize)]
pub(super) struct ReplyForm {
    to: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    body: String,
}

#[derive(Deserialize)]
pub(super) struct EditForm {
    body: String,
}

#[derive(Deserialize, Default)]
struct SendForm {
    #[serde(default)]
    verdict: String,
    #[serde(default)]
    note: String,
}

pub(super) async fn comment(
    State(app): Shared,
    Path((project, name)): Path<(String, String)>,
    headers: HeaderMap,
    Form(input): Form<NewComment>,
) -> Response {
    let back = format!("/p/{project}/docs/{name}");
    blocking(move || {
        add_comment(
            &app,
            Scope::Project(&project),
            &name,
            &headers,
            &input,
            &back,
        )
    })
    .await
}

pub(super) async fn user_comment(
    State(app): Shared,
    Path(name): Path<String>,
    headers: HeaderMap,
    Form(input): Form<NewComment>,
) -> Response {
    let back = format!("/u/docs/{name}");
    blocking(move || add_comment(&app, Scope::User, &name, &headers, &input, &back)).await
}

fn add_comment(
    app: &Arc<App>,
    scope: Scope,
    name: &str,
    headers: &HeaderMap,
    input: &NewComment,
    back: &str,
) -> Response {
    if !same_origin(headers, &app.listen) {
        return fail(
            StatusCode::FORBIDDEN,
            "comments come only from this site's own pages",
        );
    }
    let found = match docs::find(&app.home, scope, name) {
        Ok(found) => found,
        Err(e) => return app.fail_error(&e),
    };
    let id = if comments::check_id(&input.id).is_ok() {
        input.id.clone()
    } else {
        comments::new_id()
    };
    let anchor = comments::Anchor {
        ui_target: None,
        before: (!input.before.trim().is_empty()).then(|| input.before.clone()),
        after: (!input.after.trim().is_empty()).then(|| input.after.clone()),
        nth: input.nth,
        section: (!input.section.trim().is_empty()).then(|| input.section.clone()),
        intent: (!input.intent.trim().is_empty()).then(|| input.intent.clone()),
    };
    if let Err(e) = comments::add_anchored(
        &found.comments_dir(),
        &id,
        &app.owner,
        &input.quote,
        &input.body,
        anchor,
    ) {
        return app.fail(StatusCode::BAD_REQUEST, &e.to_string());
    }
    app.sync.trigger();
    Redirect::to(&format!("{back}#{id}")).into_response()
}

pub(super) async fn reply_comment(
    State(app): Shared,
    Path((project, name)): Path<(String, String)>,
    headers: HeaderMap,
    Form(input): Form<ReplyForm>,
) -> Response {
    let back = format!("/p/{project}/docs/{name}");
    blocking(move || {
        handle_reply(
            &app,
            Scope::Project(&project),
            &name,
            &headers,
            &input,
            &back,
        )
    })
    .await
}

pub(super) async fn user_reply_comment(
    State(app): Shared,
    Path(name): Path<String>,
    headers: HeaderMap,
    Form(input): Form<ReplyForm>,
) -> Response {
    let back = format!("/u/docs/{name}");
    blocking(move || handle_reply(&app, Scope::User, &name, &headers, &input, &back)).await
}

fn handle_reply(
    app: &Arc<App>,
    scope: Scope,
    name: &str,
    headers: &HeaderMap,
    input: &ReplyForm,
    back: &str,
) -> Response {
    if !same_origin(headers, &app.listen) {
        return fail(
            StatusCode::FORBIDDEN,
            "replies come only from this site's own pages",
        );
    }
    let found = match docs::find(&app.home, scope, name) {
        Ok(found) => found,
        Err(e) => return app.fail_error(&e),
    };
    let status = if input.status.trim().is_empty() {
        "open"
    } else {
        input.status.trim()
    };
    let body = input.body.trim();
    if body.is_empty() && status == "open" {
        let already_open = comments::load(&found.comments_dir())
            .ok()
            .and_then(|l| l.threads.into_iter().find(|t| t.id == input.to))
            .is_some_and(|t| t.status == "open");
        if already_open {
            return app.fail(StatusCode::BAD_REQUEST, "a reply needs a text");
        }
    }
    if let Err(e) = comments::reply(
        &found.comments_dir(),
        &input.to,
        &app.owner,
        None,
        status,
        body,
    ) {
        return app.fail(StatusCode::BAD_REQUEST, &e.to_string());
    }
    app.sync.trigger();
    Redirect::to(&format!("{back}#{}", input.to)).into_response()
}

pub(super) async fn edit_comment(
    State(app): Shared,
    Path((project, name, id)): Path<(String, String, String)>,
    headers: HeaderMap,
    Form(input): Form<EditForm>,
) -> Response {
    let back = format!("/p/{project}/docs/{name}");
    blocking(move || {
        handle_edit(
            &app,
            Scope::Project(&project),
            &name,
            &id,
            &headers,
            &input.body,
            &back,
        )
    })
    .await
}

pub(super) async fn user_edit_comment(
    State(app): Shared,
    Path((name, id)): Path<(String, String)>,
    headers: HeaderMap,
    Form(input): Form<EditForm>,
) -> Response {
    let back = format!("/u/docs/{name}");
    blocking(move || handle_edit(&app, Scope::User, &name, &id, &headers, &input.body, &back)).await
}

fn handle_edit(
    app: &Arc<App>,
    scope: Scope,
    name: &str,
    id: &str,
    headers: &HeaderMap,
    body: &str,
    back: &str,
) -> Response {
    if !same_origin(headers, &app.listen) {
        return fail(
            StatusCode::FORBIDDEN,
            "edits come only from this site's own pages",
        );
    }
    let found = match docs::find(&app.home, scope, name) {
        Ok(found) => found,
        Err(e) => return app.fail_error(&e),
    };
    if let Err(e) = comments::edit(&found.comments_dir(), id, &app.owner, body) {
        return app.fail(StatusCode::BAD_REQUEST, &e.to_string());
    }
    app.sync.trigger();
    Redirect::to(&format!("{back}#{id}")).into_response()
}

pub(super) async fn delete_comment(
    State(app): Shared,
    Path((project, name, id)): Path<(String, String, String)>,
    headers: HeaderMap,
) -> Response {
    let back = format!("/p/{project}/docs/{name}");
    blocking(move || handle_delete(&app, Scope::Project(&project), &name, &id, &headers, &back))
        .await
}

pub(super) async fn user_delete_comment(
    State(app): Shared,
    Path((name, id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let back = format!("/u/docs/{name}");
    blocking(move || handle_delete(&app, Scope::User, &name, &id, &headers, &back)).await
}

fn handle_delete(
    app: &Arc<App>,
    scope: Scope,
    name: &str,
    id: &str,
    headers: &HeaderMap,
    back: &str,
) -> Response {
    if !same_origin(headers, &app.listen) {
        return fail(
            StatusCode::FORBIDDEN,
            "deletes come only from this site's own pages",
        );
    }
    let found = match docs::find(&app.home, scope, name) {
        Ok(found) => found,
        Err(e) => return app.fail_error(&e),
    };
    if let Err(e) = comments::delete(&found.comments_dir(), id, &app.owner) {
        return app.fail(StatusCode::BAD_REQUEST, &e.to_string());
    }
    app.sync.trigger();
    Redirect::to(&format!("{back}#a3t_comments")).into_response()
}

pub(super) async fn answer_question(
    State(app): Shared,
    Path((project, name)): Path<(String, String)>,
    headers: HeaderMap,
    body: String,
) -> Response {
    let back = format!("/p/{project}/docs/{name}");
    blocking(move || {
        handle_question(
            &app,
            Scope::Project(&project),
            &name,
            &headers,
            &body,
            &back,
        )
    })
    .await
}

pub(super) async fn user_answer_question(
    State(app): Shared,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: String,
) -> Response {
    let back = format!("/u/docs/{name}");
    blocking(move || handle_question(&app, Scope::User, &name, &headers, &body, &back)).await
}

fn decode_form_component(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                if let (Some(h), Some(l)) = (hi, lo) {
                    out.push(((h << 4) | l) as u8);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn handle_question(
    app: &Arc<App>,
    scope: Scope,
    name: &str,
    headers: &HeaderMap,
    body: &str,
    back: &str,
) -> Response {
    if !same_origin(headers, &app.listen) {
        return fail(
            StatusCode::FORBIDDEN,
            "answers come only from this site's own pages",
        );
    }
    let found = match docs::find(&app.home, scope, name) {
        Ok(found) => found,
        Err(e) => return app.fail_error(&e),
    };
    let mut question = String::new();
    let mut choices = Vec::new();
    let mut custom_selected = false;
    let mut custom_text = String::new();
    let mut note = String::new();
    for pair in body.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let k = decode_form_component(k);
        let v = decode_form_component(v);
        match k.as_str() {
            "question" => question = v,
            "choices" if v.is_empty() => {
                if custom_selected {
                    return app.fail(
                        StatusCode::BAD_REQUEST,
                        "Select the custom answer only once.",
                    );
                }
                custom_selected = true;
            }
            "choices" => choices.push(v),
            "custom_choice" => custom_text = v,
            "note" => note = v,
            _ => {}
        }
    }
    let text = match docs::read(&found) {
        Ok(text) => text,
        Err(e) => return app.fail_error(&e),
    };
    let parsed = docs::document_questions(&text);
    let Some(block) = parsed.blocks.iter().find(|q| q.key == question) else {
        return app.fail(
            StatusCode::BAD_REQUEST,
            "This question has changed. Reload the document.",
        );
    };
    if !block.valid {
        return app.fail(
            StatusCode::BAD_REQUEST,
            "This question needs a correction by its author.",
        );
    }
    let distinct: std::collections::BTreeSet<_> = choices.iter().collect();
    let custom_choice = custom_selected.then(|| custom_text.trim());
    let count = choices.len() + usize::from(custom_selected);
    if distinct.len() != choices.len()
        || (custom_selected && block.options.is_empty())
        || (!block.multi && count > 1)
        || (block.typed && count == 0)
        || choices
            .iter()
            .any(|choice| !block.options.iter().any(|opt| &opt.label == choice))
    {
        return app.fail(
            StatusCode::BAD_REQUEST,
            "Choose a current option or write your own answer.",
        );
    }
    let loaded = match comments::load(&found.comments_dir()) {
        Ok(loaded) => loaded,
        Err(e) => return app.fail_error(&e),
    };
    let previous = loaded
        .questions
        .iter()
        .find(|answer| answer.question == question);
    if !previous.is_some_and(|a| {
        a.listed_choices() == choices
            && a.custom_choice.as_deref() == custom_choice
            && a.note == note.trim()
    }) && let Err(e) = comments::answer_question_with_custom(
        &found.comments_dir(),
        &question,
        &app.owner,
        choices,
        custom_choice,
        &note,
    ) {
        return app.fail(StatusCode::BAD_REQUEST, &e.to_string());
    }
    let target = if previous.is_some() {
        format!("a3t_question-{question}")
    } else {
        docs::next_question(&parsed.blocks, &loaded.questions, Some(&question))
            .filter(|q| q.key != question)
            .map_or_else(
                || "a3t_review-questions".to_string(),
                |q| format!("a3t_question-{}", q.key),
            )
    };
    app.sync.trigger();
    Redirect::to(&format!("{back}#{target}")).into_response()
}

fn parse_send_form(body: &str) -> SendForm {
    let mut form = SendForm::default();
    for pair in body.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        match decode_form_component(k).as_str() {
            "verdict" => form.verdict = decode_form_component(v),
            "note" => form.note = decode_form_component(v),
            _ => {}
        }
    }
    form
}

pub(super) async fn send(
    State(app): Shared,
    Path((project, name)): Path<(String, String)>,
    headers: HeaderMap,
    body: String,
) -> Response {
    let back = format!("/p/{project}/docs/{name}");
    let input = parse_send_form(&body);
    blocking(move || {
        send_round(
            &app,
            Scope::Project(&project),
            &name,
            &headers,
            &input,
            &back,
        )
    })
    .await
}

pub(super) async fn user_send(
    State(app): Shared,
    Path(name): Path<String>,
    headers: HeaderMap,
    body: String,
) -> Response {
    let back = format!("/u/docs/{name}");
    let input = parse_send_form(&body);
    blocking(move || send_round(&app, Scope::User, &name, &headers, &input, &back)).await
}

fn send_round(
    app: &Arc<App>,
    scope: Scope,
    name: &str,
    headers: &HeaderMap,
    input: &SendForm,
    back: &str,
) -> Response {
    if !same_origin(headers, &app.listen) {
        return fail(
            StatusCode::FORBIDDEN,
            "a round is sent only from this site's own pages",
        );
    }
    let found = match docs::find(&app.home, scope, name) {
        Ok(found) => found,
        Err(e) => return app.fail_error(&e),
    };
    let verdict = if input.verdict.trim().is_empty() {
        "request_changes"
    } else {
        input.verdict.trim()
    };
    let sent = docs::blob(&app.home, &found).and_then(|blob| {
        let id = comments::send_verdict(
            &found.comments_dir(),
            &app.owner,
            &blob,
            verdict,
            &input.note,
        )?;
        if verdict == "approve" {
            docs::set_status_if_in_review(&found, "approved")?;
        }
        Ok(id)
    });
    if let Err(e) = sent {
        return app.fail(StatusCode::BAD_REQUEST, &e.to_string());
    }
    app.sync.trigger();
    Redirect::to(&format!("{back}#a3t_comments")).into_response()
}
