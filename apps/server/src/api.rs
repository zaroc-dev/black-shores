use crate::{auth, commands, connect, fake};
use axum::{
    Extension, Json, Router,
    extract::{Path, RawQuery, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use tokio_postgres::Client;

#[derive(Debug)]
pub struct Error(pub StatusCode, pub Value);

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.0, Json(self.1)).into_response()
    }
}

impl From<tokio_postgres::Error> for Error {
    fn from(e: tokio_postgres::Error) -> Self {
        internal(e)
    }
}

pub(crate) fn internal(e: impl std::fmt::Debug) -> Error {
    eprintln!("Database error: {e:?}");
    Error(
        StatusCode::INTERNAL_SERVER_ERROR,
        json!({"error":"database_error"}),
    )
}

pub type Result<T> = std::result::Result<T, Error>;
type Reply = Result<Json<Value>>;

pub fn missing() -> Error {
    Error(StatusCode::NOT_FOUND, json!({"error":"not_found"}))
}

pub fn invalid() -> Error {
    Error(StatusCode::BAD_REQUEST, json!({"error":"invalid_input"}))
}

pub fn forbidden() -> Error {
    Error(StatusCode::FORBIDDEN, json!({"error":"forbidden"}))
}

pub async fn database() -> Result<Client> {
    let c = connect().await.map_err(internal)?;
    if c.query_opt(
        "SELECT
            FROM local_workspace w
            JOIN actor a ON w.id=a.workspace_id
            WHERE a.id='owner' AND a.disabled_at IS NULL",
        &[],
    )
    .await?
    .is_none()
    {
        return Err(forbidden());
    }
    Ok(c)
}

pub fn router() -> Router {
    let mut app = Router::new()
        .route("/api/projects", get(projects).post(create_project))
        .route("/api/projects/{key}", get(project))
        .route(
            "/api/projects/{key}/update",
            post(command).with_state("project.update"),
        )
        .route(
            "/api/projects/{key}/archive",
            post(command).with_state("project.archive"),
        )
        .route(
            "/api/projects/{key}/restore",
            post(command).with_state("project.restore"),
        )
        .route(
            "/api/projects/{key}/epics",
            get(project_epics).post(create_epic),
        )
        .route(
            "/api/epics/{id}/update",
            post(command).with_state("epic.update"),
        )
        .route(
            "/api/epics/{id}/delete",
            post(command).with_state("epic.delete"),
        )
        .route(
            "/api/issues/{id}/epic",
            post(command).with_state("issue.epic"),
        )
        .route(
            "/api/issues/{id}/update",
            post(command).with_state("issue.update"),
        )
        .route(
            "/api/issues/{id}/dependencies",
            post(command).with_state("issue.dependencies"),
        )
        .route("/api/projects/{key}/board", get(board))
        .route("/api/issues/{id}", get(issue))
        .route("/api/issues/{id}/run", get(run))
        .route("/api/issues/{id}/artifacts", get(issue_artifacts))
        .route("/api/artifacts", get(|| async { artifacts(None).await }))
        .route("/api/revisions/{id}", get(revision))
        .route("/api/revisions/{id}/files/{name}", get(file))
        .route("/api/conversations", get(conversations))
        .route(
            "/api/conversations/new",
            post(conversation).with_state("conversation.new"),
        )
        .route(
            "/api/conversations/{id}/messages",
            post(conversation).with_state("conversation.send"),
        )
        .route(
            "/api/conversations/{id}/branch",
            post(conversation).with_state("conversation.branch"),
        )
        .route(
            "/api/messages/{id}/retry",
            post(conversation).with_state("conversation.retry"),
        )
        .route("/api/decisions", get(decisions))
        .route("/api/agents", get(list_agents).post(create_agent))
        .route("/api/agents/{id}", get(get_agent))
        .route("/api/agents/{id}/export", get(export_agent))
        .route(
            "/api/agents/{id}/update",
            post(profile_command).with_state("profile.update"),
        )
        .route(
            "/api/agents/{id}/promote",
            post(profile_command).with_state("profile.promote"),
        )
        .route(
            "/api/agents/{id}/disable",
            post(profile_command).with_state("profile.disable"),
        )
        .route(
            "/api/agents/{id}/enable",
            post(profile_command).with_state("profile.enable"),
        )
        .route(
            "/api/profile-definitions",
            get(list_profile_definitions).post(create_profile_definition),
        )
        .route(
            "/api/profile-definitions/{id}/update",
            post(profile_command).with_state("profile_definition.update"),
        )
        .route(
            "/api/profile-definitions/{id}/request-agent",
            post(profile_command).with_state("agent_request.create"),
        )
        .route("/api/coordinator/handover", post(coordinator_handover))
        .route("/api/auth/session", get(auth::session))
        .route("/api/auth/login", post(auth::login))
        .route("/api/auth/setup", post(auth::setup))
        .route("/api/auth/logout", post(auth::logout))
        .route("/api/auth/password", post(auth::change_password));
    for op in [
        "create", "priority", "move", "assign", "reviews", "complete",
    ] {
        let path = if op == "create" {
            "/api/projects/{key}/issues".into()
        } else {
            format!("/api/issues/{{id}}/{op}")
        };
        app = app.route(&path, post(command).with_state(op));
    }
    app
}

/// Every route, including readiness, behind the authentication guard.
pub fn service(ready: axum::routing::MethodRouter) -> Router {
    router()
        .route("/api/ready", ready)
        .layer(axum::middleware::from_fn(auth::guard))
}

/// The authenticated actor; routes mounted without the guard (unit tests) act as owner.
fn actor_ctx(actor: Option<Extension<auth::Actor>>) -> auth::Actor {
    actor.map_or_else(auth::Actor::owner, |Extension(a)| a)
}

fn actor(who: Option<Extension<auth::Actor>>) -> String {
    actor_ctx(who).id
}

async fn command(
    State(op): State<&'static str>,
    who: Option<Extension<auth::Actor>>,
    Path(target): Path<String>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Reply {
    let Json(body) = body.map_err(|_| invalid())?;
    commands::submit(&actor(who), op, &target, body)
        .await
        .map(Json)
}

async fn create_project(
    who: Option<Extension<auth::Actor>>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Reply {
    let Json(body) = body.map_err(|_| invalid())?;
    commands::submit(&actor(who), "project.create", "", body)
        .await
        .map(Json)
}

async fn create_epic(
    who: Option<Extension<auth::Actor>>,
    Path(key): Path<String>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Reply {
    let Json(body) = body.map_err(|_| invalid())?;
    commands::submit(&actor(who), "epic.create", &key, body)
        .await
        .map(Json)
}

async fn list_agents() -> Reply {
    crate::profiles::list_agents().await.map(Json)
}

async fn get_agent(Path(id): Path<String>) -> Reply {
    crate::profiles::get_agent(&id).await.map(Json)
}

async fn export_agent(Path(id): Path<String>) -> Reply {
    crate::profiles::export_agent(&id).await.map(Json)
}

async fn list_profile_definitions() -> Reply {
    crate::profiles::list_definitions().await.map(Json)
}

async fn create_profile_definition(
    who: Option<Extension<auth::Actor>>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Reply {
    let Json(body) = body.map_err(|_| invalid())?;
    crate::profiles::submit(&actor_ctx(who), "profile_definition.create", "", body)
        .await
        .map(Json)
}

async fn create_agent(
    who: Option<Extension<auth::Actor>>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Reply {
    let Json(body) = body.map_err(|_| invalid())?;
    crate::profiles::submit(&actor_ctx(who), "agent.create", "", body)
        .await
        .map(Json)
}

async fn coordinator_handover(
    who: Option<Extension<auth::Actor>>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Reply {
    let Json(body) = body.map_err(|_| invalid())?;
    crate::profiles::submit(&actor_ctx(who), "coordinator.handover", "", body)
        .await
        .map(Json)
}

async fn profile_command(
    State(op): State<&'static str>,
    who: Option<Extension<auth::Actor>>,
    Path(target): Path<String>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Reply {
    let Json(body) = body.map_err(|_| invalid())?;
    crate::profiles::submit(&actor_ctx(who), op, &target, body)
        .await
        .map(Json)
}

async fn one(sql: &str, key: &str) -> Reply {
    let c = database().await?;
    Ok(Json(
        c.query_opt(sql, &[&key]).await?.ok_or_else(missing)?.get(0),
    ))
}

async fn projects(RawQuery(query): RawQuery) -> Reply {
    let c = database().await?;
    let include_archived = match query.as_deref() {
        None => false,
        Some("includeArchived=true") => true,
        Some(_) => return Err(invalid()),
    };
    Ok(Json(
        c.query_one(
            "SELECT jsonb_build_object('projects', coalesce(jsonb_agg(doc
            ORDER BY key DESC), '[]'::jsonb))
            FROM project_json
            WHERE $1 OR archived_at IS NULL",
            &[&include_archived],
        )
        .await?
        .get(0),
    ))
}

async fn project(Path(key): Path<String>) -> Reply {
    one("SELECT doc FROM project_json WHERE key=$1", &key).await
}

async fn project_epics(Path(key): Path<String>) -> Reply {
    one(
        "SELECT jsonb_build_object(
            'project', p.doc,
            'epics', coalesce((SELECT jsonb_agg(doc ORDER BY position, id)
                FROM epic_json WHERE project_key=$1), '[]'::jsonb)
         )
         FROM project_json p
         WHERE p.key=$1",
        &key,
    )
    .await
}

async fn board(Path(key): Path<String>) -> Reply {
    one(
        "SELECT jsonb_build_object('project',p.doc,'profiles',
            coalesce((SELECT jsonb_agg(jsonb_build_object('id',f.id,'name',a.name)
            ORDER BY a.name COLLATE \"C\", f.id COLLATE \"C\")
            FROM profile f
            JOIN actor a ON a.id=f.specialist_actor_id AND a.workspace_id=f.workspace_id
            JOIN local_workspace w ON w.id=f.workspace_id
            WHERE a.kind='specialist' AND a.disabled_at IS NULL),'[]'::jsonb),
            'epics',coalesce((SELECT jsonb_agg(doc
            ORDER BY position,id)
            FROM epic_json
            WHERE project_key=$1),'[]'::jsonb),
            'issues',coalesce((SELECT jsonb_agg(doc
            ORDER BY position,id)
            FROM issue_json
            WHERE project_key=$1),'[]'))
            FROM project_json p
            WHERE p.key=$1",
        &key,
    )
    .await
}

async fn issue(Path(id): Path<String>) -> Reply {
    one("SELECT doc FROM issue_json WHERE id=$1", &id).await
}

async fn revision(Path(id): Path<String>) -> Reply {
    one("SELECT doc FROM revision_json WHERE id=$1", &id).await
}

async fn run(Path(id): Path<String>) -> Reply {
    one(
        "SELECT jsonb_build_object('run',(SELECT jsonb_build_object('id',id,'state',state,
            'progress',CASE WHEN state='succeeded' THEN 100 ELSE
            least(95,greatest(0,floor(extract(epoch
            FROM now()-started_at)*50))) END,
            'message',CASE WHEN state='succeeded' THEN 'Ready for review' ELSE 'Building fixture'
            END)
            FROM run
            WHERE issue_id=$1
            ORDER BY started_at DESC LIMIT 1))
            FROM issue_json
            WHERE id=$1",
        &id,
    )
    .await
}

async fn issue_artifacts(Path(id): Path<String>) -> Reply {
    artifacts(Some(id)).await
}

async fn artifacts(id: Option<String>) -> Reply {
    let c = database().await?;
    Ok(Json(
        c.query_opt(
            "SELECT jsonb_build_object('artifacts',coalesce((SELECT jsonb_agg(doc
            ORDER BY created_at DESC,id)
            FROM artifact_json
            WHERE $1::text IS NULL OR issue_id=$1),'[]'))
            WHERE $1 IS NULL OR EXISTS(SELECT
            FROM issue_json
            WHERE id=$1)",
            &[&id],
        )
        .await?
        .ok_or_else(missing)?
        .get(0),
    ))
}

async fn file(Path((id, name)): Path<(String, String)>) -> Result<Response> {
    let c = database().await?;
    let row = c
        .query_opt(
            "SELECT b.bytes,a.kind,r.number
                    FROM revision_file f
                    JOIN blob b ON b.id=f.blob_id
                    JOIN revision r ON r.id=f.revision_id
                    JOIN artifact a ON a.id=r.artifact_id
                    JOIN issue_json i ON i.id=a.issue_id
                    JOIN local_workspace w ON w.id=b.workspace_id
                    WHERE f.revision_id=$1 AND f.name=$2",
            &[&id, &name],
        )
        .await?
        .ok_or_else(missing)?;
    let bytes: Vec<u8> = row.get(0);
    let fixture = fake::output(row.get(1), row.get(2));
    if fixture.bytes != bytes || fixture.name != name {
        return Err(missing());
    }
    Ok((
        [
            ("content-type", fixture.media),
            ("x-content-type-options", "nosniff"),
            (
                "content-security-policy",
                "sandbox; default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'self'",
            ),
        ],
        bytes,
    )
        .into_response())
}

async fn conversations() -> Reply {
    crate::conversations::list().await.map(Json)
}

async fn conversation(
    State(op): State<&'static str>,
    who: Option<Extension<auth::Actor>>,
    target: Option<Path<String>>,
    body: std::result::Result<Json<Value>, JsonRejection>,
) -> Reply {
    let Json(body) = body.map_err(|_| invalid())?;
    let target = target.map(|Path(t)| t).unwrap_or_default();
    crate::conversations::submit(&actor(who), op, &target, body)
        .await
        .map(Json)
}

async fn decisions() -> Reply {
    database().await?;
    if crate::fixtures_enabled() {
        return Ok(Json(fake::decisions()));
    }
    Ok(Json(json!({"decisions": []})))
}
