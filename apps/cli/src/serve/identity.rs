// Who sends a request to an ag server. Every request carries a token: a
// person's or an agent session's as a bearer header, or the cookie of a
// browser that signed in. A browser signs in once with a link that ends in
// `?ag_token=<a person's token>`: the server makes the browser a sign-in of
// its own, sets it as a cookie and sends the browser on without the token.
//
// A plain `ag serve` of a store has no people: its pages write as the owner
// of the store, and a request carries no viewer.

use super::access::{bearer_token, cookies_named, login_link_named, secure_request, see_other};
use super::fail;
use ag_core::server::{Actor, Db, Server, db::WEB_TTL, history};
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use std::sync::{Arc, Mutex};

const COOKIE: &str = "ag_session";
const QUERIES: [&str; 2] = ["ag_token", "az_token"];

// The person or agent behind a request, when the web view is an ag server.
#[derive(Clone, Default)]
pub(crate) struct Viewer(pub(crate) Option<Actor>);

impl<S: Send + Sync> FromRequestParts<S> for Viewer {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(parts
            .extensions
            .get::<Viewer>()
            .cloned()
            .unwrap_or_default())
    }
}

pub(super) struct ServerMode {
    pub(super) server: Server,
    pub(super) db: Mutex<Db>,
}

impl ServerMode {
    pub(super) fn open(server: Server) -> ag_core::Result<ServerMode> {
        let db = server.open()?;
        Ok(ServerMode {
            server,
            db: Mutex::new(db),
        })
    }

    fn authenticate(&self, token: &str) -> Option<Actor> {
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        match db.authenticate(token) {
            Ok(actor) => actor,
            Err(e) => {
                eprintln!("ag: cannot check a token: {e}");
                None
            }
        }
    }

    fn actor_of(&self, headers: &HeaderMap) -> Option<Actor> {
        let bearer = headers
            .get_all(header::AUTHORIZATION)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .filter_map(bearer_token)
            .find_map(|t| self.authenticate(t));
        bearer.or_else(|| {
            cookies_named(headers, COOKIE)
                .collect::<Vec<_>>()
                .into_iter()
                .find_map(|c| self.authenticate(c))
        })
    }

    // Records a write: one commit of the history, and a line of the log.
    pub(super) fn wrote(&self, actor: &Actor, action: &str, target: &str) {
        let subject = format!("{action} {target}");
        let commit =
            match history::commit(self.server.root(), &history::Author::Actor(actor), &subject) {
                Ok(id) => id,
                Err(e) => {
                    eprintln!("ag: cannot record {subject} in the history: {e}");
                    None
                }
            };
        let db = self.db.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = db.record(actor, action, target, commit.as_deref()) {
            eprintln!("ag: cannot log {subject}: {e}");
        }
    }
}

fn refused() -> Response {
    let mut response = fail(
        StatusCode::UNAUTHORIZED,
        "this ag server needs a token: open a page once with ?ag_token=<your token> added to the address, or send the token as a bearer header",
    );
    response.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        HeaderValue::from_static("Bearer realm=\"ag\""),
    );
    response
}

pub(super) async fn require(
    mode: Arc<ServerMode>,
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let login = matches!(*req.method(), Method::GET | Method::HEAD)
        .then(|| login_link_named(req.uri(), &QUERIES))
        .flatten();
    if let Some((token, target)) = login {
        let work = mode.clone();
        let headers = req.headers().clone();
        let signed_in = tokio::task::spawn_blocking(move || {
            let person = work.authenticate(&token).filter(|a| a.agent.is_none());
            match person {
                Some(person) => {
                    let db = work.db.lock().unwrap_or_else(|e| e.into_inner());
                    db.add_web_token(&person).ok().map(Some)
                }
                // A stale link still shows the page to a browser that
                // already holds its cookie.
                None => work.actor_of(&headers).map(|_| None),
            }
        })
        .await
        .ok()
        .flatten();
        return match signed_in {
            Some(Some(cookie)) => {
                let extra = if secure_request(req.headers()) {
                    "; Secure"
                } else {
                    ""
                };
                let cookie = format!(
                    "{COOKIE}={cookie}; Path=/; HttpOnly; SameSite=Lax; Max-Age={WEB_TTL}{extra}"
                );
                see_other(&target, Some(&cookie))
            }
            Some(None) => see_other(&target, None),
            None => refused(),
        };
    }
    let work = mode.clone();
    let headers = req.headers().clone();
    let actor = tokio::task::spawn_blocking(move || work.actor_of(&headers))
        .await
        .ok()
        .flatten();
    let Some(actor) = actor else {
        return refused();
    };
    req.extensions_mut().insert(Viewer(Some(actor)));
    next.run(req).await
}
