use super::{App, Shared, same_origin};
use ag_core::Home;
use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// A wrong address must not keep the host in a sync loop.
const MISS_INTERVAL: Duration = Duration::from_secs(10);
// A page waits this long for the sync that its miss asked for.
const MISS_WAIT: Duration = Duration::from_secs(15);
// A hung network or SSH prompt must not wedge the sync worker forever.
const SYNC_TIMEOUT: Duration = Duration::from_secs(120);
const MAX_STDERR: u64 = 64 * 1024;

// One worker owns every sync of this server, so one runs at a time and a
// request that goes away never leaves a second one behind. The wish for a
// sync holds one bit: all requests that arrive while a sync runs make one
// more sync after it.
pub(super) struct SyncWorker {
    exe: Option<PathBuf>,
    wanted: tokio::sync::Notify,
    started: AtomicU64,
    done: tokio::sync::watch::Sender<u64>,
    failed: AtomicBool,
    last_miss: Mutex<Option<Instant>>,
}

impl SyncWorker {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(SyncWorker {
            exe: std::env::current_exe().ok().map(normalize_exe_path),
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
        if ag_core::sync::unsent(home).is_ok_and(|unsent| !unsent) {
            self.failed.store(false, Ordering::Relaxed);
            return false;
        }
        true
    }

    pub(super) async fn run(self: Arc<Self>) {
        loop {
            self.wanted.notified().await;
            self.started.fetch_add(1, Ordering::SeqCst);
            let exe = resolve_sync_exe(self.exe.as_deref());
            // The error can name a remote outside the store, so it goes to the
            // server log and the page only says that sync failed.
            let error = run_command_with_timeout(&exe, &["sync"], SYNC_TIMEOUT).await;
            if let Some(e) = &error {
                eprintln!("a3t: sync failed: {e}");
            }
            self.failed.store(error.is_some(), Ordering::Relaxed);
            self.done.send_modify(|count| *count += 1);
        }
    }
}

// On Linux `/proc/self/exe` appends " (deleted)" after an atomic upgrade.
// Strip that suffix so the worker spawns the newly installed binary.
fn normalize_exe_path(path: PathBuf) -> PathBuf {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return path;
    };
    let Some(clean) = name.strip_suffix(" (deleted)") else {
        return path;
    };
    if clean.is_empty() {
        return path;
    }
    path.with_file_name(clean)
}

fn resolve_sync_exe(startup_exe: Option<&Path>) -> PathBuf {
    if let Some(exe) = startup_exe
        && exe.is_file()
    {
        return exe.to_path_buf();
    }
    PathBuf::from("az")
}

async fn run_command_with_timeout(exe: &Path, args: &[&str], timeout: Duration) -> Option<String> {
    let mut cmd = tokio::process::Command::new(exe);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => return Some(e.to_string()),
    };
    let pid = child.id();
    let stderr_task = child.stderr.take().map(|stderr| {
        tokio::spawn(async move {
            let mut buf = Vec::new();
            let mut limited = tokio::io::AsyncReadExt::take(stderr, MAX_STDERR);
            let _ = tokio::io::AsyncReadExt::read_to_end(&mut limited, &mut buf).await;
            let mut sink = tokio::io::sink();
            let _ = tokio::io::copy(&mut limited.into_inner(), &mut sink).await;
            buf
        })
    });
    match tokio::time::timeout(timeout, child.wait()).await {
        Ok(Ok(status)) if status.success() => {
            if let Some(task) = stderr_task {
                task.abort();
            }
            None
        }
        Ok(Ok(status)) => {
            let stderr = match stderr_task {
                Some(mut task) => {
                    match tokio::time::timeout(Duration::from_secs(2), &mut task).await {
                        Ok(Ok(buf)) => buf,
                        Ok(Err(_)) => Vec::new(),
                        Err(_) => {
                            task.abort();
                            Vec::new()
                        }
                    }
                }
                None => Vec::new(),
            };
            let msg = String::from_utf8_lossy(&stderr).trim().to_string();
            if msg.is_empty() {
                Some(format!("sync exited with {status}"))
            } else {
                Some(msg)
            }
        }
        Ok(Err(e)) => {
            if let Some(task) = stderr_task {
                task.abort();
            }
            Some(e.to_string())
        }
        Err(_) => {
            if let Some(raw) = pid.and_then(|p| i32::try_from(p).ok()) {
                let _ = nix::sys::signal::killpg(
                    nix::unistd::Pid::from_raw(raw),
                    nix::sys::signal::Signal::SIGKILL,
                );
            }
            let _ = child.kill().await;
            if let Some(task) = stderr_task {
                task.abort();
            }
            Some(format!("sync timed out after {}s", timeout.as_secs()))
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

// `ag sync` on another machine sends this after a push, and does not wait.
// A request from a page of another site carries that site's Origin.
pub(super) async fn sync_signal(State(app): Shared, headers: HeaderMap) -> Response {
    // An ag server is the source of truth and syncs with no one.
    if app.server.is_some() {
        return app.fail(StatusCode::NOT_FOUND, "an ag server does not sync");
    }
    if headers.contains_key("origin") && !same_origin(&headers, &app.listen) {
        return app.fail(StatusCode::FORBIDDEN, "sync signal from another site");
    }
    app.sync.trigger();
    StatusCode::ACCEPTED.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_exe_path_strips_linux_deleted_suffix() {
        assert_eq!(
            normalize_exe_path(PathBuf::from("/usr/local/bin/az (deleted)")),
            PathBuf::from("/usr/local/bin/az")
        );
        assert_eq!(
            normalize_exe_path(PathBuf::from("/usr/local/bin/az")),
            PathBuf::from("/usr/local/bin/az")
        );
        assert_eq!(
            normalize_exe_path(PathBuf::from(" (deleted)")),
            PathBuf::from(" (deleted)")
        );
    }

    #[test]
    fn resolve_sync_exe_falls_back_when_startup_path_is_missing() {
        let missing = PathBuf::from("/nonexistent/path/to/az-missing-test");
        assert_eq!(resolve_sync_exe(Some(&missing)), PathBuf::from("az"));
        assert_eq!(resolve_sync_exe(None), PathBuf::from("az"));
        let current = std::env::current_exe().unwrap();
        assert_eq!(resolve_sync_exe(Some(&current)), current);
    }

    #[tokio::test]
    async fn run_command_with_timeout_kills_stalled_command_and_grandchildren() {
        let pid_file = std::env::temp_dir().join(format!(
            "a3t-sync-timeout-pid-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let script = format!("sleep 10 & echo $! > {}; wait", pid_file.display());
        let started = Instant::now();
        let err = run_command_with_timeout(
            Path::new("/bin/sh"),
            &["-c", &script],
            Duration::from_millis(200),
        )
        .await;
        let elapsed = started.elapsed();
        assert!(
            err.as_deref().is_some_and(|m| m.contains("timed out")),
            "expected timeout error, got {err:?}"
        );
        assert!(elapsed < Duration::from_secs(3), "took {elapsed:?}");
        if let Ok(raw) = std::fs::read_to_string(&pid_file)
            && let Ok(grandchild) = raw.trim().parse::<i32>()
        {
            let _ = std::fs::remove_file(&pid_file);
            // Give the kernel a brief moment to clean up the killed grandchild.
            let mut dead = false;
            for _ in 0..20 {
                if nix::sys::signal::kill(nix::unistd::Pid::from_raw(grandchild), None).is_err() {
                    dead = true;
                    break;
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            assert!(dead, "grandchild pid {grandchild} survived sync timeout");
        } else {
            let _ = std::fs::remove_file(&pid_file);
            panic!("grandchild pid file was not written before timeout");
        }
    }

    #[tokio::test]
    async fn run_command_with_timeout_reports_success_and_stderr() {
        assert_eq!(
            run_command_with_timeout(
                Path::new("/bin/sh"),
                &["-c", "exit 0"],
                Duration::from_secs(5)
            )
            .await,
            None
        );
        let err = run_command_with_timeout(
            Path::new("/bin/sh"),
            &["-c", "echo boom >&2; exit 2"],
            Duration::from_secs(5),
        )
        .await;
        assert_eq!(err.as_deref(), Some("boom"));
    }
}
