// The ag server's JSON API, for the CLI and agents. Each route answers as
// the person or agent session that the request's token names.

use super::{App, Viewer};
use axum::Json;
use axum::Router;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::Serialize;
use std::sync::Arc;

pub(super) const PREFIX: &str = "/api/v1";

pub(super) fn mount(router: Router<Arc<App>>) -> Router<Arc<App>> {
    router.route(&format!("{PREFIX}/whoami"), get(whoami))
}

#[derive(Serialize)]
struct Whoami {
    person: String,
    agent: Option<String>,
    machine: Option<String>,
    session: Option<String>,
    // How the server names this actor in its history and log.
    actor: String,
    // The author name that comments and replies from this actor record.
    author: String,
}

async fn whoami(viewer: Viewer) -> Response {
    let Some(actor) = viewer.0 else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let seat = actor.agent.as_ref();
    Json(Whoami {
        person: actor.person.clone(),
        agent: seat.map(|s| s.name.clone()),
        machine: seat.map(|s| s.machine.clone()),
        session: seat.map(|s| s.session.clone()),
        actor: actor.to_string(),
        author: actor.comment_author(),
    })
    .into_response()
}
