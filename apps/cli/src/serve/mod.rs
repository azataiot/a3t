mod docs;
mod feedback;
mod inspector;
mod pages;
mod search;
mod sync;

use crate::view::{Crumb, Layout};
use a3t_core::{ErrorKind, Home};
use askama::Template;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub(crate) fn serve(
    home: Home,
    listen: &str,
    allow_hosts: &[String],
    pages_host: Option<&str>,
) -> a3t_core::Result<()> {
    let owner = a3t_core::user_settings::UserSettings::load()?
        .owner()
        .to_string();
    let pages_host = pages_host
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty());
    if let Some(ref ph) = pages_host
        && (ph.contains("://") || ph.contains(['/', '?', '#', ' ', '@']))
    {
        return Err(a3t_core::Error::invalid(format!(
            "--pages-host {ph:?} must be a host name (with optional port) and no scheme or path"
        )));
    }
    let runtime = tokio::runtime::Runtime::new()?;
    runtime.block_on(async move {
        let listener = tokio::net::TcpListener::bind(listen).await?;
        let local = listener.local_addr()?;
        let mut hosts = allow_hosts.to_vec();
        hosts.push(local.to_string());
        if let Some(ref ph) = pages_host
            && hosts.iter().any(|h| h.eq_ignore_ascii_case(ph))
        {
            return Err(a3t_core::Error::new(format!(
                "--pages-host {ph:?} must differ from --listen and --allow-host so pages run on their own origin"
            )));
        }
        println!("listening on {local}");
        let hosts = Arc::new(hosts);
        let pages_host_mw = Arc::new(pages_host.clone());
        let app = Arc::new(App {
            home,
            listen: local.to_string(),
            pages_host,
            owner,
            sync: sync::SyncWorker::new(),
            times_cache: Mutex::new(None),
            link_cache: Mutex::default(),
        });
        tokio::spawn(app.sync.clone().run());
        let routes = Router::new()
            .route("/", get(docs::index))
            .route("/ui-feedback", get(feedback::index).post(feedback::save))
            .route("/ui-feedback/target/{id}", get(feedback::target))
            .route("/sync", post(sync::sync_signal))
            .route(pages::PIERRE, get(pages::pierre_asset))
            .route(pages::MERMAID, get(pages::mermaid_asset))
            .route("/assets/react-grab-0.2.0.mjs", get(async |headers: HeaderMap| {
                pages::javascript_asset(headers, include_bytes!("../../assets/react-grab-0.2.0.mjs.gz")).await
            }))
            .route(&crate::assets::STYLE.href, get(async |headers: HeaderMap| {
                crate::assets::STYLE.serve(&headers)
            }))
            .route(&crate::assets::BASE_JS.href, get(async |headers: HeaderMap| {
                crate::assets::BASE_JS.serve(&headers)
            }))
            .route(&crate::assets::UI_FEEDBACK_JS.href, get(async |headers: HeaderMap| {
                crate::assets::UI_FEEDBACK_JS.serve(&headers)
            }))
            .route(&crate::assets::INSPECTOR_JS.href, get(async |headers: HeaderMap| {
                crate::assets::INSPECTOR_JS.serve(&headers)
            }))
            .route(&crate::assets::DOC_JS.href, get(async |headers: HeaderMap| {
                crate::assets::DOC_JS.serve(&headers)
            }))
            .route("/search", get(search::search_page))
            .route("/search/results", get(search::search_results))
            .route("/p/{project}", get(docs::project))
            .route("/p/{project}/docs/{doc}", get(docs::doc).post(docs::comment))
            .route("/p/{project}/docs/{doc}/send", post(docs::send))
            .route("/p/{project}/docs/{doc}/reply", post(docs::reply_comment))
            .route(
                "/p/{project}/docs/{doc}/comment/{id}/edit",
                post(docs::edit_comment),
            )
            .route(
                "/p/{project}/docs/{doc}/comment/{id}/delete",
                post(docs::delete_comment),
            )
            .route(
                "/p/{project}/docs/{doc}/question",
                post(docs::answer_question),
            )
            .route("/p/{project}/docs/{doc}/diff", get(docs::doc_diff))
            .route("/p/{project}/docs/{doc}/rev", get(docs::doc_rev))
            .route("/p/{project}/docs/{doc}/preview/{*asset}", get(inspector::project_preview))
            .route("/p/{project}/docs/{doc}/connections", get(inspector::project_connections))
            .route("/p/{project}/docs/{doc}/files/{*asset}", get(docs::doc_asset))
            .route("/u/docs/{doc}", get(docs::user_doc).post(docs::user_comment))
            .route("/u/docs/{doc}/send", post(docs::user_send))
            .route("/u/docs/{doc}/reply", post(docs::user_reply_comment))
            .route(
                "/u/docs/{doc}/comment/{id}/edit",
                post(docs::user_edit_comment),
            )
            .route(
                "/u/docs/{doc}/comment/{id}/delete",
                post(docs::user_delete_comment),
            )
            .route(
                "/u/docs/{doc}/question",
                post(docs::user_answer_question),
            )
            .route("/u/docs/{doc}/diff", get(docs::user_doc_diff))
            .route("/u/docs/{doc}/rev", get(docs::user_doc_rev))
            .route("/u/docs/{doc}/preview/{*asset}", get(inspector::user_preview))
            .route("/u/docs/{doc}/connections", get(inspector::user_connections))
            .route("/u/docs/{doc}/files/{*asset}", get(docs::user_doc_asset))
            .route("/p/{project}/sheets/{sheet}", get(docs::sheet))
            .route("/p/{project}/pages/{page}", get(pages::page_slash))
            .route("/p/{project}/pages/{page}/", get(pages::page_index))
            .route("/p/{project}/pages/{page}/{*asset}", get(pages::page_asset))
            .with_state(app.clone());
        let retry = routes.clone();
        let app = routes
            .layer(axum::middleware::from_fn(move |req, next| {
                let (app, retry) = (app.clone(), retry.clone());
                async move { sync::again_after_a_miss(app, retry, req, next).await }
            }))
            .layer(axum::middleware::from_fn(move |req, next| {
                let hosts = hosts.clone();
                let pages_host = pages_host_mw.clone();
                async move { known_host(hosts, pages_host, req, next).await }
            }))
            .layer(axum::middleware::from_fn(security_headers));
        axum::serve(listener, app).await?;
        Ok(())
    })
}

type TimesCache = Option<(Option<String>, Arc<HashMap<String, i64>>)>;

struct App {
    home: Home,
    listen: String,
    pages_host: Option<String>,
    owner: String,
    sync: Arc<sync::SyncWorker>,
    times_cache: Mutex<TimesCache>,
    link_cache: Mutex<a3t_core::docs::MarkdownLinkCache>,
}

impl App {
    fn fail(&self, status: StatusCode, message: &str) -> Response {
        fail(status, &shown(&self.home, message))
    }

    fn fail_error(&self, e: &a3t_core::Error) -> Response {
        let status = match e.kind() {
            ErrorKind::NotFound => StatusCode::NOT_FOUND,
            ErrorKind::Conflict => StatusCode::CONFLICT,
            ErrorKind::Invalid => StatusCode::BAD_REQUEST,
            ErrorKind::Permission | ErrorKind::Other => StatusCode::INTERNAL_SERVER_ERROR,
        };
        self.fail(status, &e.to_string())
    }

    // Caches full-history commit times by the store HEAD commit id so repeated
    // page loads skip `git log`.
    fn commit_times(&self, unread: &mut Vec<String>) -> Arc<HashMap<String, i64>> {
        let history_error = |e: a3t_core::Error, unread: &mut Vec<String>| {
            eprintln!("a3t: cannot read the store history: {e}");
            unread.push(
                "the change times, since git could not read the store history (the server log has the error), so the order may be wrong"
                    .to_string(),
            );
            Arc::new(HashMap::new())
        };
        let head = match a3t_core::git::head_id(&self.home.root) {
            Ok(head) => head,
            Err(e) => return history_error(e, unread),
        };
        if let Ok(guard) = self.times_cache.lock()
            && let Some((cached_head, cached)) = guard.as_ref()
            && *cached_head == head
        {
            return cached.clone();
        }
        match a3t_core::docs::commit_times(&self.home) {
            Ok(times) => {
                let arc = Arc::new(times);
                if let Ok(mut guard) = self.times_cache.lock() {
                    *guard = Some((head, arc.clone()));
                }
                arc
            }
            Err(e) => history_error(e, unread),
        }
    }
}

type Shared = State<Arc<App>>;

async fn blocking<F>(work: F) -> Response
where
    F: FnOnce() -> Response + Send + 'static,
{
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, &e.to_string()))
}

pub(super) fn stream_file(path: &std::path::Path) -> a3t_core::Result<(u64, axum::body::Body)> {
    const CHUNK: usize = 64 * 1024;
    let file = std::fs::File::open(path).map_err(|e| a3t_core::Error::io(path, e))?;
    let meta = file.metadata().map_err(|e| a3t_core::Error::io(path, e))?;
    if meta.is_dir() {
        return Err(a3t_core::Error::io(
            path,
            std::io::Error::from(std::io::ErrorKind::IsADirectory),
        ));
    }
    if !meta.is_file() {
        return Err(a3t_core::Error::invalid(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    let len = meta.len();
    if len == 0 {
        return Ok((0, axum::body::Body::empty()));
    }
    let reader = tokio::io::AsyncReadExt::take(tokio::fs::File::from_std(file), len);
    let stream = futures_util::stream::try_unfold(reader, |mut reader| async move {
        let remaining = reader.limit();
        if remaining == 0 {
            return Ok::<_, std::io::Error>(None);
        }
        let cap = usize::try_from(remaining).map_or(CHUNK, |r| r.min(CHUNK));
        let mut buf = bytes::BytesMut::with_capacity(cap);
        let n = tokio::io::AsyncReadExt::read_buf(&mut reader, &mut buf).await?;
        if n == 0 {
            Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "file truncated while streaming",
            ))
        } else {
            Ok(Some((buf.freeze(), reader)))
        }
    });
    Ok((len, axum::body::Body::from_stream(stream)))
}

// Non-page app routes must not be framed by another site: framing would let
// a foreign page clickjack write forms with this server's own Origin. Routes
// that already set a sandbox CSP (doc files) keep it.
async fn security_headers(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let is_page = pages::is_page_route(req.uri().path());
    let mut response = next.run(req).await;
    if !is_page {
        let headers = response.headers_mut();
        headers
            .entry(header::X_FRAME_OPTIONS)
            .or_insert(HeaderValue::from_static("DENY"));
        headers
            .entry(header::CONTENT_SECURITY_POLICY)
            .or_insert(HeaderValue::from_static(
                "frame-ancestors 'none'; script-src 'self' 'wasm-unsafe-eval'",
            ));
        headers
            .entry(header::X_CONTENT_TYPE_OPTIONS)
            .or_insert(HeaderValue::from_static("nosniff"));
        headers
            .entry(header::REFERRER_POLICY)
            .or_insert(HeaderValue::from_static("same-origin"));
    }
    response
}

// Only the configured names and the listen address are answered. A hostile
// domain pointed at this address by DNS sends its own Host and is refused.
// When --pages-host is set, that host serves only /p/<project>/pages/... and
// refuses every other route.
async fn known_host(
    hosts: Arc<Vec<String>>,
    pages_host: Arc<Option<String>>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let host = req
        .headers()
        .get("host")
        .and_then(|h| h.to_str().ok())
        .unwrap_or("");
    if let Some(ph) = pages_host.as_deref()
        && host.eq_ignore_ascii_case(ph)
    {
        if pages::is_page_route(req.uri().path()) {
            return next.run(req).await;
        }
        return fail(StatusCode::NOT_FOUND, "only pages live on this host");
    }
    if hosts.iter().any(|h| h.eq_ignore_ascii_case(host)) {
        next.run(req).await
    } else {
        fail(StatusCode::MISDIRECTED_REQUEST, "unknown host")
    }
}

// A comment may only come from a page of this server. A foreign site open
// in the same browser sends its own Origin and is refused. A named host is
// reached only through the TLS proxy, so a plain http page of that name is
// not this server's and is refused too. The listen address itself is plain
// http.
fn same_origin(headers: &HeaderMap, listen: &str) -> bool {
    let host = headers.get("host").and_then(|h| h.to_str().ok());
    let origin = headers.get("origin").and_then(|o| o.to_str().ok());
    match (host, origin) {
        (Some(host), Some(origin)) => {
            let scheme = if host.eq_ignore_ascii_case(listen) {
                "http://"
            } else {
                "https://"
            };
            origin
                .strip_prefix(scheme)
                .is_some_and(|h| h.eq_ignore_ascii_case(host))
        }
        _ => false,
    }
}

// Every message for the browser passes here. A path shows from the store
// root, so the server's folder layout never reaches the page.
fn shown(home: &Home, message: &str) -> String {
    let root = home.root.display().to_string();
    message
        .replace(&format!("{root}/"), "")
        .replace(&root, "the store")
}

fn render(page: impl Template) -> Response {
    match page.render() {
        Ok(html) => Html(html).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response(),
    }
}

#[derive(Template)]
#[template(path = "error.html")]
struct ErrorPage {
    layout: Layout,
    code: u16,
    message: String,
}

fn fail(status: StatusCode, message: &str) -> Response {
    let reason = status.canonical_reason().unwrap_or("error");
    let page = ErrorPage {
        layout: Layout::new(reason, vec![home_crumb(), Crumb::here(reason)]),
        code: status.as_u16(),
        message: message.to_string(),
    };
    (status, render(page)).into_response()
}

fn home_crumb() -> Crumb {
    Crumb::link("a3t", "/".to_string())
}

fn project_crumb(project: &str) -> Crumb {
    Crumb::link(project, format!("/p/{project}"))
}

const QUERY_VALUE_SET: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.');

// Only letters, digits and `-_.` pass into a link's query as they are.
fn query_value(value: &str) -> String {
    percent_encoding::utf8_percent_encode(value, QUERY_VALUE_SET).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encoders_preserve_exact_unreserved_sets() {
        assert_eq!(query_value("a-b_c.1~ /?&é"), "a-b_c.1%7E%20%2F%3F%26%C3%A9");
        assert_eq!(
            docs::href_path("dir/a-b_c.1~ #?é"),
            "dir/a-b_c.1~%20%23%3F%C3%A9"
        );
    }
}
