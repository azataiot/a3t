use super::{App, Shared, same_origin};
use a3t_core::Home;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// A wrong address must not keep the host in a sync loop.
const MISS_INTERVAL: Duration = Duration::from_secs(10);
// A page waits this long for the sync that its miss asked for.
const MISS_WAIT: Duration = Duration::from_secs(15);

// One worker owns every sync of this server, so one runs at a time and a
// request that goes away never leaves a second one behind. The wish for a
// sync holds one bit: all requests that arrive while a sync runs make one
// more sync after it.
pub(super) struct SyncWorker {
    wanted: tokio::sync::Notify,
    started: AtomicU64,
    done: tokio::sync::watch::Sender<u64>,
    failed: AtomicBool,
    last_miss: Mutex<Option<Instant>>,
}

impl SyncWorker {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(SyncWorker {
            wanted: tokio::sync::Notify::new(),
            started: AtomicU64::new(0),
            done: tokio::sync::watch::Sender::new(0),
            failed: AtomicBool::new(false),
            last_miss: Mutex::new(None),
        })
    }

    pub(super) fn trigger(&self) {
        self.wanted.notify_one();
    }

    // Waits for a sync that starts after this call. A sync that runs now may
    // have fetched before the remote changed, so the next one counts.
    async fn sync_and_wait(&self) {
        let mut done = self.done.subscribe();
        let target = self.started.load(Ordering::SeqCst) + 1;
        self.wanted.notify_one();
        let reached = done.wait_for(|count| *count >= target);
        let _ = tokio::time::timeout(MISS_WAIT, reached).await;
    }

    fn miss_is_due(&self) -> bool {
        let Ok(mut last) = self.last_miss.lock() else {
            return false;
        };
        if last.is_some_and(|at| at.elapsed() < MISS_INTERVAL) {
            return false;
        }
        *last = Some(Instant::now());
        true
    }

    // A later sync, such as the timer's, may have sent what the failed one
    // left behind. The banner stays only while something is still unsent.
    // Runs without holding any lock.
    pub(super) fn failed_unsent(&self, home: &Home) -> bool {
        if !self.failed.load(Ordering::Relaxed) {
            return false;
        }
        if a3t_core::sync::unsent(home).is_ok_and(|unsent| !unsent) {
            self.failed.store(false, Ordering::Relaxed);
            return false;
        }
        true
    }

    pub(super) async fn run(self: Arc<Self>) {
        loop {
            self.wanted.notified().await;
            self.started.fetch_add(1, Ordering::SeqCst);
            let result = tokio::task::spawn_blocking(|| {
                std::process::Command::new(std::env::current_exe()?)
                    .arg("sync")
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::piped())
                    .output()
            })
            .await;
            // The error can name a remote outside the store, so it goes to the
            // server log and the page only says that sync failed.
            let error = match result {
                Ok(Ok(out)) if out.status.success() => None,
                Ok(Ok(out)) => Some(String::from_utf8_lossy(&out.stderr).trim().to_string()),
                Ok(Err(e)) => Some(e.to_string()),
                Err(e) => Some(e.to_string()),
            };
            if let Some(e) = &error {
                eprintln!("a3t: sync failed: {e}");
            }
            self.failed.store(error.is_some(), Ordering::Relaxed);
            self.done.send_modify(|count| *count += 1);
        }
    }
}

// A browser names a request that a page of another site makes for an image,
// a script or a frame. Such a request must not start a sync, as the signal
// must not. A link from another site to a page is a document, and it may.
fn embedded_by_another_site(headers: &HeaderMap) -> bool {
    let is = |name: &str, value: &str| headers.get(name).is_some_and(|v| v == value);
    is("sec-fetch-site", "cross-site") && !is("sec-fetch-dest", "document")
}

// Another machine can push a doc and hand out its address before this host
// pulls. A page that is not found gets one sync and one more look.
pub(super) async fn again_after_a_miss(
    app: Arc<App>,
    routes: Router,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let path = req.uri().path();
    let store_page = req.method() == axum::http::Method::GET
        && (path.starts_with("/p/") || path.starts_with("/u/"))
        && !path.ends_with("/rev")
        && !path.ends_with("/diff")
        && !embedded_by_another_site(req.headers());
    let again = store_page.then(|| (req.uri().clone(), req.headers().clone()));
    let response = next.run(req).await;
    let Some((uri, headers)) = again else {
        return response;
    };
    if response.status() != StatusCode::NOT_FOUND || !app.sync.miss_is_due() {
        return response;
    }
    app.sync.sync_and_wait().await;
    let mut second = axum::extract::Request::new(axum::body::Body::empty());
    *second.uri_mut() = uri;
    *second.headers_mut() = headers;
    match tower::ServiceExt::oneshot(routes, second).await {
        Ok(found) => found,
        Err(never) => match never {},
    }
}

// `az sync` on another machine sends this after a push, and does not wait.
// A request from a page of another site carries that site's Origin.
pub(super) async fn sync_signal(State(app): Shared, headers: HeaderMap) -> Response {
    if headers.contains_key("origin") && !same_origin(&headers, &app.listen) {
        return app.fail(StatusCode::FORBIDDEN, "sync signal from another site");
    }
    app.sync.trigger();
    StatusCode::ACCEPTED.into_response()
}
