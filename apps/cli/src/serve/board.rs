// The board: who works on what. It shows the agent sessions that work now
// and where, with the tasks each one holds, then the tasks that are claimed,
// open and done lately, in the projects the viewer reads. Only an ag server
// has sessions and tasks, so a store's own web view has no board.

use super::{App, Shared, Viewer, blocking, home_crumb, project_crumb, render};
use crate::view::{self, Ago, Badge, Crumb, Layout};
use ag_core::server::db::{Level, Task, TaskFilter, TaskState};
use askama::Template;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Deserialize;

const DONE_SHOWN: usize = 10;

#[derive(Deserialize)]
pub(super) struct BoardQuery {
    #[serde(default)]
    project: Option<String>,
}

struct SessionRow {
    id: String,
    actor: String,
    project: Option<String>,
    branch: Option<String>,
    worktree: Option<String>,
    seen: Ago,
    tasks: Vec<TaskRef>,
}

struct TaskRef {
    id: i64,
    title: String,
}

struct TaskRow {
    id: i64,
    title: String,
    project: String,
    badge: Badge,
    who: String,
    when: Ago,
    note: Option<String>,
}

#[derive(Template)]
#[template(path = "board.html")]
struct BoardPage {
    layout: Layout,
    project: Option<String>,
    working: Vec<SessionRow>,
    claimed: Vec<TaskRow>,
    open: Vec<TaskRow>,
    done: Vec<TaskRow>,
}

pub(super) async fn board(
    State(app): Shared,
    viewer: Viewer,
    Query(query): Query<BoardQuery>,
) -> Response {
    blocking(move || render_board(&app, &viewer, query.project)).await
}

fn render_board(app: &App, viewer: &Viewer, project: Option<String>) -> Response {
    let Some(mode) = &app.server else {
        return app.fail(
            StatusCode::NOT_FOUND,
            "the board shows an ag server's sessions and tasks, and this is a store's web view",
        );
    };
    let reach = match app.reach(viewer) {
        Ok(reach) => reach,
        Err(e) => return app.fail_error(&e),
    };
    if let Some(p) = &project
        && !reach.can(p, Level::Read)
    {
        return app.fail(
            StatusCode::FORBIDDEN,
            &format!("you may not read the project {p}"),
        );
    }
    let wanted = |p: &str| project.as_deref().is_none_or(|want| want == p);
    let sessions = match crate::serve::api::working(app, viewer) {
        Ok(found) => found,
        Err(e) => return app.fail_error(&e),
    };
    let tasks = {
        let db = mode.db.lock().unwrap_or_else(|e| e.into_inner());
        db.tasks(None, TaskFilter::All)
    };
    let tasks: Vec<Task> = match tasks {
        Ok(found) => found
            .into_iter()
            .filter(|t| reach.can(&t.project, Level::Read) && wanted(&t.project))
            .collect(),
        Err(e) => return app.fail_error(&e),
    };
    let now = view::now();
    let working = sessions
        .into_iter()
        .filter(|s| project.is_none() || s.project.as_deref().is_some_and(wanted))
        .map(|s| SessionRow {
            tasks: tasks
                .iter()
                .filter(|t| {
                    t.state == TaskState::Claimed && t.holder_session.as_deref() == Some(&s.id)
                })
                .map(|t| TaskRef {
                    id: t.id,
                    title: t.title.clone(),
                })
                .collect(),
            seen: view::ago(now, s.last_seen_at),
            id: s.id,
            actor: s.actor,
            project: s.project,
            branch: match (s.branch, s.head) {
                (Some(b), Some(h)) => Some(format!("{b}@{}", h.get(..7).unwrap_or(&h))),
                (b, h) => b.or(h),
            },
            worktree: s.worktree,
        })
        .collect();
    let row = |t: &Task| task_row(now, t);
    let claimed = tasks
        .iter()
        .filter(|t| t.state == TaskState::Claimed)
        .map(row)
        .collect();
    let open = tasks
        .iter()
        .filter(|t| t.state == TaskState::Open)
        .map(row)
        .collect();
    let done = tasks
        .iter()
        .filter(|t| t.state == TaskState::Done)
        .take(DONE_SHOWN)
        .map(row)
        .collect();
    let mut crumbs = vec![home_crumb()];
    if let Some(p) = &project {
        crumbs.push(project_crumb(p));
    }
    crumbs.push(Crumb::here("Board"));
    render(BoardPage {
        layout: Layout::new("Board", crumbs),
        project,
        working,
        claimed,
        open,
        done,
    })
}

fn task_row(now: i64, t: &Task) -> TaskRow {
    let (label, class) = match t.state {
        TaskState::Open => ("open", "attn"),
        TaskState::Claimed => ("claimed", "draft"),
        TaskState::Done => ("done", "ok"),
    };
    let who = match (t.state, &t.holder, &t.handed_to) {
        (TaskState::Open, _, Some(to)) => format!("handed to {to}"),
        (TaskState::Open, _, None) => "anyone".to_string(),
        (_, Some(holder), _) => holder.clone(),
        _ => String::new(),
    };
    TaskRow {
        id: t.id,
        title: t.title.clone(),
        project: t.project.clone(),
        badge: Badge {
            label: label.to_string(),
            class,
        },
        who,
        when: view::ago(now, t.updated_at),
        note: t.note.clone(),
    }
}
