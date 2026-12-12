// The rules and skills that agents read, over the API, so a machine with no
// store links them from the server. `u` holds the global rules and the hub
// skills; a project holds its own AGENTS.md and skills.

use super::{WRITE_TURN, base_of, blocking, failed, reader, scope_of, writer};
use crate::serve::{App, Shared, Viewer};
use ag_core::docs::Scope;
use ag_core::kit;
use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

pub(super) fn mount(router: Router<Arc<App>>, at: &dyn Fn(&str) -> String) -> Router<Arc<App>> {
    router
        .route(&at("/p/{project}/rules"), get(read_rules).put(write_rules))
        .route(&at("/u/rules"), get(read_rules).put(write_rules))
        .route(&at("/p/{project}/skills"), get(read_skills))
        .route(&at("/u/skills"), get(read_skills))
}

type Parts = Option<Path<BTreeMap<String, String>>>;

fn project_of(parts: Parts) -> Option<String> {
    parts.and_then(|Path(p)| p.get("project").cloned())
}

// A project route names a project the server has.
fn known(app: &App, scope: Scope) -> ag_core::Result<()> {
    match scope {
        Scope::Project(p) => {
            ag_core::docs::check_part(p)?;
            if app.home.project(p).is_dir() {
                Ok(())
            } else {
                Err(ag_core::Error::not_found(format!("no project named {p}")))
            }
        }
        Scope::User => Ok(()),
    }
}

async fn read_rules(State(app): Shared, viewer: Viewer, parts: Parts) -> Response {
    if let Err(response) = reader(viewer) {
        return response;
    }
    let project = project_of(parts);
    blocking(move || {
        let scope = scope_of(project.as_deref());
        match known(&app, scope).and_then(|()| kit::read_rules(&app.home, scope)) {
            Ok(rules) => Json(rules).into_response(),
            Err(e) => failed(&app, &e),
        }
    })
    .await
}

#[derive(Deserialize)]
struct RulesWrite {
    text: String,
    #[serde(default)]
    base: Option<String>,
}

#[derive(Serialize)]
struct RulesWritten {
    revision: String,
    created: bool,
    changed: bool,
}

async fn write_rules(
    State(app): Shared,
    viewer: Viewer,
    headers: HeaderMap,
    parts: Parts,
    Json(input): Json<RulesWrite>,
) -> Response {
    let actor = match writer(viewer, &headers) {
        Ok(actor) => actor,
        Err(response) => return response,
    };
    let project = project_of(parts);
    blocking(move || {
        let _turn = WRITE_TURN.lock().unwrap_or_else(|e| e.into_inner());
        let scope = scope_of(project.as_deref());
        let written = known(&app, scope).and_then(|()| {
            kit::write_rules(
                &app.home,
                scope,
                &input.text,
                base_of(input.base.as_deref()),
            )
        });
        match written {
            Ok(written) => {
                if written.changed {
                    app.wrote(&Viewer(Some(actor)), "rules.write", &written.file);
                }
                let status = if written.created {
                    StatusCode::CREATED
                } else {
                    StatusCode::OK
                };
                let body = RulesWritten {
                    revision: written.revision,
                    created: written.created,
                    changed: written.changed,
                };
                (status, Json(body)).into_response()
            }
            Err(e) => failed(&app, &e),
        }
    })
    .await
}

async fn read_skills(State(app): Shared, viewer: Viewer, parts: Parts) -> Response {
    if let Err(response) = reader(viewer) {
        return response;
    }
    let project = project_of(parts);
    blocking(move || {
        let scope = scope_of(project.as_deref());
        match known(&app, scope).and_then(|()| kit::read_skills(&app.home, scope)) {
            Ok(found) => Json(found).into_response(),
            Err(e) => failed(&app, &e),
        }
    })
    .await
}
