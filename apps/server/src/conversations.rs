//! Persistent owner–coordinator conversations and their delivery outbox.
//!
//! Sending stores the owner message as `queued` inside the command transaction; no
//! network call happens there. The dispatcher submits queued messages one at a time per
//! thread, polls the provider run and stores the reply on the thread that asked, even if
//! that thread was archived by `/new` in the meantime.
use crate::{
    api::{Error, Result, database, forbidden, invalid, missing},
    commands::conflict,
    connect,
    coordinator::{self, Polled, Submitted, Turn},
};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio_postgres::{GenericClient, Transaction};

const MAX_TEXT: usize = 20_000;
/// Stop retrying an unreachable coordinator after this long and report the failure.
const GIVE_UP_UNREACHABLE_MINS: i32 = 30;
/// A run that has not finished after this long is reported as failed.
const GIVE_UP_RUNNING_MINS: i32 = 120;

static ONLINE: AtomicBool = AtomicBool::new(false);

pub fn set_online(online: bool) {
    ONLINE.store(online, Ordering::Relaxed);
}

pub fn is_online() -> bool {
    ONLINE.load(Ordering::Relaxed)
}

pub async fn refresh_health() {
    let online = match &coordinator::settings().adapter {
        Some(adapter) => adapter.healthy().await,
        None => false,
    };
    set_online(online);
}

fn coordinator_doc() -> Value {
    let s = coordinator::settings();
    let adapter = s.adapter.as_ref().map(coordinator::Adapter::label);
    json!({
        "name": s.name,
        "configured": adapter.is_some(),
        "adapter": adapter,
        // Only a real adapter is ever presented as the live coordinator.
        "live": adapter == Some("hermes"),
        "online": adapter.is_some() && ONLINE.load(Ordering::Relaxed),
    })
}

const THREAD_JSON: &str = "
    jsonb_build_object(
        'id', t.id, 'kind', t.kind, 'title', t.title, 'archivedAt', t.archived_at,
        'createdAt', t.created_at, 'sourceThreadId', t.source_thread_id,
        'messages', coalesce((SELECT jsonb_agg(jsonb_build_object(
            'id', m.id, 'seq', m.seq, 'role', m.role, 'text', m.text, 'state', m.state,
            'error', m.error, 'replyTo', m.reply_to, 'adapter', m.adapter,
            'createdAt', m.created_at) ORDER BY m.seq)
            FROM conversation_message m WHERE m.thread_id = t.id), '[]'::jsonb))";

async fn thread_doc(c: &impl GenericClient, id: &str) -> Result<Value> {
    Ok(c.query_opt(
        &format!(
            "SELECT {THREAD_JSON} FROM conversation_thread t
             JOIN local_workspace w ON w.id = t.workspace_id WHERE t.id = $1"
        ),
        &[&id],
    )
    .await?
    .ok_or_else(missing)?
    .get(0))
}

pub async fn list() -> Result<Value> {
    let c = database().await?;
    let row = c
        .query_one(
            &format!(
                "SELECT
                    (SELECT t.id FROM conversation_thread t JOIN local_workspace w
                        ON w.id = t.workspace_id
                     WHERE t.kind = 'primary' AND t.archived_at IS NULL),
                    coalesce((SELECT jsonb_agg({THREAD_JSON}
                        ORDER BY t.archived_at IS NOT NULL, t.created_at DESC, t.id)
                     FROM conversation_thread t
                     JOIN local_workspace w ON w.id = t.workspace_id), '[]'::jsonb)"
            ),
            &[],
        )
        .await?;
    let primary: Option<String> = row.get(0);
    let threads: Value = row.get(1);
    Ok(json!({"coordinator": coordinator_doc(), "primaryId": primary, "threads": threads}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Send {
    text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct NewPrimary {
    expected_primary_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Branch {
    title: String,
    #[serde(default)]
    source_message_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

fn parse<T: for<'de> Deserialize<'de>>(body: Value) -> Result<T> {
    serde_json::from_value(body).map_err(|_| invalid())
}

fn title_from(text: &str) -> String {
    let line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let mut title: String = line.trim().chars().take(60).collect();
    if line.trim().chars().count() > 60 {
        title.push('…');
    }
    if title.is_empty() {
        "Earlier conversation".into()
    } else {
        title
    }
}

/// Owner commands on conversations, with the same receipt and replay rules as planning.
pub async fn submit(actor: &str, op: &str, target: &str, mut body: Value) -> Result<Value> {
    if actor != "owner" {
        return Err(forbidden());
    }
    let mut client = database().await?;
    let tx = client.transaction().await?;
    tx.query_opt(
        "SELECT FROM actor a JOIN local_workspace w ON a.workspace_id = w.id
         WHERE a.id = 'owner' AND a.disabled_at IS NULL FOR UPDATE OF a",
        &[],
    )
    .await?
    .ok_or_else(forbidden)?;
    let request = json!([target, body]).to_string();
    let fields = body.as_object_mut().ok_or_else(invalid)?;
    let key = fields
        .remove("idempotencyKey")
        .and_then(|v| v.as_str().map(str::to_owned))
        .filter(|k| !k.trim().is_empty() && k.len() <= 200)
        .ok_or_else(invalid)?;
    if let Some(row) = tx
        .query_opt(
            "SELECT result, request_digest = sha256(convert_to($4, 'UTF8'))
             FROM command_receipt
             WHERE workspace_id = (SELECT id FROM local_workspace)
               AND actor_id = $1 AND operation = $2 AND idempotency_key = $3",
            &[&actor, &op, &key, &request],
        )
        .await?
    {
        return if row.get(1) {
            Ok(row.get(0))
        } else {
            Err(conflict("idempotency_conflict"))
        };
    }
    let result = match op {
        "conversation.send" => send(&tx, actor, target, parse(body)?).await?,
        "conversation.new" => new_primary(&tx, parse(body)?).await?,
        "conversation.branch" => branch(&tx, target, parse(body)?).await?,
        "conversation.retry" => {
            let Empty {} = parse(body)?;
            retry(&tx, target).await?
        }
        _ => return Err(invalid()),
    };
    tx.execute(
        "INSERT INTO command_receipt(workspace_id, actor_id, operation, idempotency_key,
                                     request_digest, result)
         SELECT id, $1, $2, $3, sha256(convert_to($4, 'UTF8')), $5 FROM local_workspace",
        &[&actor, &op, &key, &request, &result],
    )
    .await?;
    tx.commit().await?;
    Ok(result)
}

async fn locked_thread(tx: &Transaction<'_>, id: &str) -> Result<(String, bool)> {
    let row = tx
        .query_opt(
            "SELECT t.kind, t.archived_at IS NOT NULL FROM conversation_thread t
             JOIN local_workspace w ON w.id = t.workspace_id WHERE t.id = $1 FOR UPDATE OF t",
            &[&id],
        )
        .await?
        .ok_or_else(missing)?;
    Ok((row.get(0), row.get(1)))
}

async fn send(tx: &Transaction<'_>, actor: &str, thread: &str, cmd: Send) -> Result<Value> {
    let text = cmd.text.trim();
    if text.is_empty() || text.chars().count() > MAX_TEXT {
        return Err(invalid());
    }
    let (_, archived) = locked_thread(tx, thread).await?;
    if archived {
        return Err(conflict("archived_thread"));
    }
    if coordinator::settings().adapter.is_none() {
        // Nothing would ever deliver it; keep the draft in the browser instead.
        return Err(conflict("coordinator_unavailable"));
    }
    let id: String = tx
        .query_one(
            "INSERT INTO conversation_message(thread_id, seq, role, author_id, text, state)
             SELECT $1, coalesce(max(seq), 0) + 1, 'owner', $2, $3, 'queued'
             FROM conversation_message WHERE thread_id = $1
             RETURNING id",
            &[&thread, &actor, &text],
        )
        .await?
        .get(0);
    Ok(json!({"messageId": id, "thread": thread_doc(tx, thread).await?}))
}

/// `/new`: archive the primary conversation and open a fresh one with a new provider
/// session. No model is invoked.
async fn new_primary(tx: &Transaction<'_>, cmd: NewPrimary) -> Result<Value> {
    let current: Option<String> = tx
        .query_opt(
            "SELECT t.id FROM conversation_thread t JOIN local_workspace w ON w.id = t.workspace_id
             WHERE t.kind = 'primary' AND t.archived_at IS NULL FOR UPDATE OF t",
            &[],
        )
        .await?
        .map(|r| r.get(0));
    if current.as_deref() != Some(cmd.expected_primary_id.as_str()) {
        return Err(Error(
            StatusCode::CONFLICT,
            json!({"error": "stale_primary", "currentPrimaryId": current}),
        ));
    }
    let current = current.unwrap();
    let first: Option<String> = tx
        .query_opt(
            "SELECT text FROM conversation_message WHERE thread_id = $1 AND role = 'owner'
             ORDER BY seq LIMIT 1",
            &[&current],
        )
        .await?
        .map(|r| r.get(0));
    tx.execute(
        "UPDATE conversation_thread SET archived_at = clock_timestamp(),
             title = CASE WHEN $2::text IS NULL THEN title ELSE $2 END
         WHERE id = $1",
        &[&current, &first.as_deref().map(title_from)],
    )
    .await?;
    let id: String = tx
        .query_one(
            "INSERT INTO conversation_thread(workspace_id, kind, title)
             SELECT id, 'primary', 'Home' FROM local_workspace RETURNING id",
            &[],
        )
        .await?
        .get(0);
    Ok(json!({
        "primaryId": id,
        "archivedId": current,
        "thread": thread_doc(tx, &id).await?,
    }))
}

/// Continue in a dedicated thread, optionally from a message of another thread.
async fn branch(tx: &Transaction<'_>, source_thread: &str, cmd: Branch) -> Result<Value> {
    let title = cmd.title.trim();
    if title.is_empty() || title.chars().count() > 200 {
        return Err(invalid());
    }
    let (source, seq): (Option<&str>, Option<i32>) = match &cmd.source_message_id {
        None => (None, None),
        Some(message) => {
            let seq: i32 = tx
                .query_opt(
                    "SELECT m.seq FROM conversation_message m
                     JOIN conversation_thread t ON t.id = m.thread_id
                     JOIN local_workspace w ON w.id = t.workspace_id
                     WHERE m.id = $1 AND m.thread_id = $2",
                    &[message, &source_thread],
                )
                .await?
                .ok_or_else(invalid)?
                .get(0);
            (Some(source_thread), Some(seq))
        }
    };
    let id: String = tx
        .query_one(
            "INSERT INTO conversation_thread(workspace_id, kind, title, source_thread_id, source_seq)
             SELECT id, 'dedicated', $1, $2, $3 FROM local_workspace RETURNING id",
            &[&title, &source, &seq],
        )
        .await?
        .get(0);
    Ok(json!({"thread": thread_doc(tx, &id).await?}))
}

async fn retry(tx: &Transaction<'_>, message: &str) -> Result<Value> {
    let row = tx
        .query_opt(
            "SELECT m.thread_id, m.state, t.archived_at IS NOT NULL
             FROM conversation_message m
             JOIN conversation_thread t ON t.id = m.thread_id
             JOIN local_workspace w ON w.id = t.workspace_id
             WHERE m.id = $1 AND m.role = 'owner' FOR UPDATE OF m",
            &[&message],
        )
        .await?
        .ok_or_else(missing)?;
    let thread: String = row.get(0);
    if row.get::<_, &str>(1) != "failed" {
        return Err(conflict("not_failed"));
    }
    if row.get(2) {
        return Err(conflict("archived_thread"));
    }
    if coordinator::settings().adapter.is_none() {
        return Err(conflict("coordinator_unavailable"));
    }
    tx.execute(
        "UPDATE conversation_message SET state = 'queued', error = NULL, provider_run_id = NULL,
             delivery_generation = delivery_generation + 1, attempts = 0,
             delivering_since = NULL, next_attempt_at = clock_timestamp()
         WHERE id = $1",
        &[&message],
    )
    .await?;
    Ok(json!({"thread": thread_doc(tx, &thread).await?}))
}

struct Claimed {
    id: String,
    thread: String,
    session: String,
    text: String,
    generation: i32,
    run: Option<String>,
}

/// Deliver queued messages and collect replies until nothing is due. Returns whether
/// any work was done.
pub async fn dispatch() -> crate::Result<bool> {
    let Some(adapter) = &coordinator::settings().adapter else {
        return Ok(false);
    };
    let mut worked = false;
    for _ in 0..50 {
        let Some(claimed) = claim().await? else {
            break;
        };
        worked = true;
        match &claimed.run {
            None => submit_one(adapter, &claimed).await?,
            Some(run) => poll_one(adapter, &claimed, run).await?,
        }
    }
    Ok(worked)
}

/// Pick one due message: a `delivering` one to poll or resubmit, or the oldest `queued`
/// message of a thread with nothing in flight.
async fn claim() -> crate::Result<Option<Claimed>> {
    let mut c = connect().await?;
    let tx = c.transaction().await?;
    let row = tx
        .query_opt(
            "SELECT m.id, m.thread_id, t.provider_session_id, m.text, m.delivery_generation,
                    m.provider_run_id
             FROM conversation_message m
             JOIN conversation_thread t ON t.id = m.thread_id
             JOIN local_workspace w ON w.id = t.workspace_id
             WHERE m.next_attempt_at <= clock_timestamp() AND (m.state = 'delivering' OR (
                 m.state = 'queued'
                 AND NOT EXISTS (SELECT FROM conversation_message x
                     WHERE x.thread_id = m.thread_id AND x.state = 'delivering')
                 AND NOT EXISTS (SELECT FROM conversation_message x
                     WHERE x.thread_id = m.thread_id AND x.state = 'queued' AND x.seq < m.seq)))
             ORDER BY m.state = 'delivering' DESC, m.next_attempt_at, m.created_at
             LIMIT 1
             FOR UPDATE OF m SKIP LOCKED",
            &[],
        )
        .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let claimed = Claimed {
        id: row.get(0),
        thread: row.get(1),
        session: row.get(2),
        text: row.get(3),
        generation: row.get(4),
        run: row.get(5),
    };
    // Reserve it briefly so a concurrent dispatcher skips it while the call is in flight.
    tx.execute(
        "UPDATE conversation_message SET state = 'delivering',
             delivering_since = coalesce(delivering_since, clock_timestamp()),
             next_attempt_at = clock_timestamp() + interval '60 seconds'
         WHERE id = $1",
        &[&claimed.id],
    )
    .await?;
    tx.commit().await?;
    Ok(Some(claimed))
}

/// History for the first provider turn of a thread continued from another thread.
async fn history(
    c: &impl GenericClient,
    m: &Claimed,
) -> crate::Result<Vec<(&'static str, String)>> {
    let earlier: bool = c
        .query_one(
            "SELECT EXISTS(SELECT FROM conversation_message
                 WHERE thread_id = $1 AND role = 'coordinator')",
            &[&m.thread],
        )
        .await?
        .get(0);
    if earlier {
        return Ok(Vec::new());
    }
    Ok(c.query(
        "SELECT s.role, s.text FROM conversation_thread t
             JOIN conversation_message s ON s.thread_id = t.source_thread_id
             WHERE t.id = $1 AND s.seq <= t.source_seq AND s.state IN ('delivered', 'received')
             ORDER BY s.seq",
        &[&m.thread],
    )
    .await?
    .into_iter()
    .map(|r| {
        let role = if r.get::<_, &str>(0) == "owner" {
            "user"
        } else {
            "assistant"
        };
        (role, r.get(1))
    })
    .collect())
}

async fn submit_one(adapter: &coordinator::Adapter, m: &Claimed) -> crate::Result<()> {
    let c = connect().await?;
    let key = format!("{}:{}", m.id, m.generation);
    let turn = Turn {
        idempotency_key: &key,
        session_id: &m.session,
        text: &m.text,
        history: history(&c, m).await?,
    };
    match adapter.submit(&turn).await {
        Submitted::Accepted(run) => {
            set_online(true);
            c.execute(
                "UPDATE conversation_message SET provider_run_id = $2, adapter = $3,
                     attempts = attempts + 1, error = NULL,
                     next_attempt_at = clock_timestamp() + interval '1 second'
                 WHERE id = $1 AND state = 'delivering'",
                &[&m.id, &run, &adapter.label()],
            )
            .await?;
        }
        Submitted::Retry(reason) => {
            set_online(false);
            c.execute(
                "UPDATE conversation_message SET
                     state = CASE WHEN delivering_since < clock_timestamp() - make_interval(mins => $3)
                                  THEN 'failed' ELSE 'queued' END,
                     error = $2, attempts = attempts + 1,
                     next_attempt_at = clock_timestamp()
                         + make_interval(secs => least(60, power(2, least(attempts, 6)))::int)
                 WHERE id = $1 AND state = 'delivering'",
                &[&m.id, &reason, &GIVE_UP_UNREACHABLE_MINS],
            )
            .await?;
        }
        Submitted::Rejected(reason) => fail(&c, &m.id, &reason).await?,
    }
    Ok(())
}

async fn fail(c: &impl GenericClient, id: &str, reason: &str) -> crate::Result<()> {
    c.execute(
        "UPDATE conversation_message SET state = 'failed', error = $2
         WHERE id = $1 AND state = 'delivering'",
        &[&id, &reason],
    )
    .await?;
    Ok(())
}

async fn poll_one(adapter: &coordinator::Adapter, m: &Claimed, run: &str) -> crate::Result<()> {
    let mut c = connect().await?;
    match adapter.poll(run).await {
        Polled::Running => {
            c.execute(
                "UPDATE conversation_message SET
                     state = CASE WHEN delivering_since < clock_timestamp() - make_interval(mins => $2)
                                  THEN 'failed' ELSE state END,
                     error = CASE WHEN delivering_since < clock_timestamp() - make_interval(mins => $2)
                                  THEN 'No reply arrived within two hours.' END,
                     next_attempt_at = clock_timestamp() + interval '2 seconds'
                 WHERE id = $1 AND state = 'delivering'",
                &[&m.id, &GIVE_UP_RUNNING_MINS],
            )
            .await?;
        }
        Polled::Retry(reason) => {
            c.execute(
                "UPDATE conversation_message SET error = $2,
                     next_attempt_at = clock_timestamp() + interval '5 seconds'
                 WHERE id = $1 AND state = 'delivering'",
                &[&m.id, &reason],
            )
            .await?;
        }
        Polled::Completed(text) => {
            let text = if text.trim().is_empty() {
                "(The coordinator finished without a text reply.)".to_owned()
            } else {
                text
            };
            let tx = c.transaction().await?;
            let updated = tx
                .execute(
                    "UPDATE conversation_message SET state = 'delivered', error = NULL
                     WHERE id = $1 AND state = 'delivering'",
                    &[&m.id],
                )
                .await?;
            if updated == 1 {
                tx.execute(
                    "INSERT INTO conversation_message(thread_id, seq, role, text, state, reply_to,
                                                      provider_run_id, adapter)
                     SELECT $1, max(seq) + 1, 'coordinator', $3, 'received', $2, $4, $5
                     FROM conversation_message WHERE thread_id = $1",
                    &[&m.thread, &m.id, &text, &run, &adapter.label()],
                )
                .await?;
            }
            tx.commit().await?;
        }
        Polled::Failed(reason) => fail(&c, &m.id, &reason).await?,
        Polled::Lost => {
            fail(
                &c,
                &m.id,
                "The coordinator no longer has this run, so its reply could not be collected.",
            )
            .await?
        }
    }
    Ok(())
}
