// Comments and review rounds of a doc, over the API: what an agent reads
// and answers in place of the comment files of a store.

use super::{blocking, failed, problem, reader, writer};
use crate::serve::{App, Shared, Viewer};
use ag_core::comments::{self, QuestionAnswer, Round, Thread};
use ag_core::docs::{self, Scope};
use ag_core::review::{self, Outcome};
use axum::Json;
use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

// The longest one request waits for a round. A client that waits longer
// asks again.
const MAX_WAIT: u64 = 60;
const POLL: Duration = Duration::from_millis(500);

pub(super) fn mount(router: Router<Arc<App>>, doc: &str) -> Router<Arc<App>> {
    router
        .route(&format!("{doc}/comments"), get(list).post(add))
        .route(&format!("{doc}/comments/{{id}}/replies"), post(reply))
        .route(&format!("{doc}/review"), get(wait))
        .route(&format!("{doc}/review/done"), post(done))
}

// The parts of a doc route: `project`, unless the doc is the user's, and
// `doc`, with `id` on a reply.
type Parts = Path<BTreeMap<String, String>>;

struct Target {
    project: Option<String>,
    doc: String,
}

impl Target {
    fn of(parts: &BTreeMap<String, String>) -> Target {
        Target {
            project: parts.get("project").cloned(),
            doc: parts.get("doc").cloned().unwrap_or_default(),
        }
    }

    fn scope(&self) -> Scope<'_> {
        match &self.project {
            Some(project) => Scope::Project(project),
            None => Scope::User,
        }
    }
}

#[derive(Serialize)]
struct Comments {
    threads: Vec<Thread>,
    questions: Vec<QuestionAnswer>,
    // Event files the server could not read, so a short list is never
    // taken for the whole one.
    unreadable: Vec<String>,
}

async fn list(State(app): Shared, viewer: Viewer, Path(parts): Parts) -> Response {
    if let Err(response) = reader(viewer) {
        return response;
    }
    let target = Target::of(&parts);
    blocking(move || {
        let loaded = docs::find(&app.home, target.scope(), &target.doc)
            .and_then(|doc| comments::load(&doc.comments_dir()));
        match loaded {
            Ok(loaded) => Json(Comments {
                threads: loaded.threads,
                questions: loaded.questions,
                unreadable: loaded.unreadable,
            })
            .into_response(),
            Err(e) => failed(&app, &e),
        }
    })
    .await
}

#[derive(Deserialize)]
struct NewComment {
    // A client's own id, so a comment sent again after a lost answer is
    // not added twice.
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    quote: String,
    body: String,
}

#[derive(Serialize)]
struct Added {
    id: String,
    author: String,
}

async fn add(
    State(app): Shared,
    viewer: Viewer,
    headers: HeaderMap,
    Path(parts): Parts,
    Json(input): Json<NewComment>,
) -> Response {
    let actor = match writer(viewer, &headers) {
        Ok(actor) => actor,
        Err(response) => return response,
    };
    let target = Target::of(&parts);
    blocking(move || {
        if input.body.trim().is_empty() {
            return problem(StatusCode::BAD_REQUEST, "a comment needs a body");
        }
        let id = input.id.unwrap_or_else(comments::new_id);
        let author = actor.comment_author();
        let added = docs::find(&app.home, target.scope(), &target.doc).and_then(|doc| {
            comments::check_id(&id)?;
            let dir = doc.comments_dir();
            let id = comments::add(&dir, &id, &author, &input.quote, &input.body)?;
            Ok((dir, id))
        });
        match added {
            Ok((dir, id)) => {
                app.wrote(&Viewer(Some(actor)), "comment.add", &dir);
                (StatusCode::CREATED, Json(Added { id, author })).into_response()
            }
            Err(e) => failed(&app, &e),
        }
    })
    .await
}

#[derive(Deserialize)]
struct NewReply {
    // open, addressed, done or declined.
    status: String,
    #[serde(default)]
    body: String,
}

async fn reply(
    State(app): Shared,
    viewer: Viewer,
    headers: HeaderMap,
    Path(parts): Parts,
    Json(input): Json<NewReply>,
) -> Response {
    let actor = match writer(viewer, &headers) {
        Ok(actor) => actor,
        Err(response) => return response,
    };
    let target = Target::of(&parts);
    let to = parts.get("id").cloned().unwrap_or_default();
    blocking(move || {
        let author = actor.comment_author();
        let by = actor.detected();
        let replied = docs::find(&app.home, target.scope(), &target.doc).and_then(|doc| {
            let dir = doc.comments_dir();
            comments::reply(&dir, &to, &author, by.as_ref(), &input.status, &input.body)?;
            Ok(dir)
        });
        match replied {
            Ok(dir) => {
                app.wrote(&Viewer(Some(actor)), "comment.reply", &dir);
                (StatusCode::CREATED, Json(Added { id: to, author })).into_response()
            }
            Err(e) => failed(&app, &e),
        }
    })
    .await
}

#[derive(Deserialize)]
struct WaitQuery {
    // Seconds to wait for a round before answering "waiting".
    #[serde(default)]
    wait: u64,
}

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
enum Review {
    // The owner sent the doc: answer each thread, then say done.
    Round {
        round: Box<Round>,
        threads: Vec<Thread>,
        questions: Vec<QuestionAnswer>,
        warnings: Vec<String>,
    },
    // The doc left review with this status: stop waiting.
    Ended {
        status: String,
    },
    // No round yet: ask again.
    Waiting,
}

async fn wait(
    State(app): Shared,
    viewer: Viewer,
    Path(parts): Parts,
    Query(query): Query<WaitQuery>,
) -> Response {
    if let Err(response) = reader(viewer) {
        return response;
    }
    let target = Arc::new(Target::of(&parts));
    let until = Instant::now() + Duration::from_secs(query.wait.min(MAX_WAIT));
    loop {
        let (work, look) = (app.clone(), target.clone());
        let checked =
            tokio::task::spawn_blocking(move || review::check(&work.home, look.scope(), &look.doc))
                .await;
        let review = match checked {
            Ok(Ok(Some(Outcome::Round {
                round,
                threads,
                questions,
                warnings,
            }))) => Review::Round {
                round,
                threads,
                questions,
                warnings,
            },
            Ok(Ok(Some(Outcome::Ended(status)))) => Review::Ended { status },
            Ok(Ok(Some(Outcome::TimedOut) | None)) => Review::Waiting,
            Ok(Err(e)) => return failed(&app, &e),
            Err(e) => return problem(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        };
        let now = Instant::now();
        if !matches!(review, Review::Waiting) || now >= until {
            return Json(review).into_response();
        }
        tokio::time::sleep(POLL.min(until - now)).await;
    }
}

#[derive(Serialize)]
struct Answered {
    round: String,
}

async fn done(
    State(app): Shared,
    viewer: Viewer,
    headers: HeaderMap,
    Path(parts): Parts,
) -> Response {
    let actor = match writer(viewer, &headers) {
        Ok(actor) => actor,
        Err(response) => return response,
    };
    let target = Target::of(&parts);
    blocking(move || {
        let author = actor.comment_author();
        let by = actor.detected();
        let answered = review::done(&app.home, target.scope(), &target.doc, &author, by.as_ref())
            .and_then(|round| {
                let doc = docs::find(&app.home, target.scope(), &target.doc)?;
                Ok((round, doc.comments_dir()))
            });
        match answered {
            Ok((round, dir)) => {
                app.wrote(&Viewer(Some(actor)), "review.done", &dir);
                Json(Answered { round }).into_response()
            }
            Err(e) => failed(&app, &e),
        }
    })
    .await
}
