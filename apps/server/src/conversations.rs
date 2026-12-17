//! Persistent owner–coordinator conversations and their delivery outbox.
//!
//! Sending stores the owner message as `queued` inside the command transaction; no
//! network call happens there. The dispatcher submits queued messages one at a time per
//! thread, polls the provider run and stores the reply on the thread that asked, even if
//! that thread was archived by `/new` in the meantime.
//!
//! While a run waits on an approval prompt the dispatcher records it on the message. The
//! owner's decision (or an autonomous thread's automatic `once`) is stored by a command and
//! relayed by the dispatcher to the exact run, prompt and execution generation. Tool events
//! are copied as untrusted display text.
use crate::{
    api::{Error, Result, database, forbidden, invalid, missing},
    commands::conflict,
    connect,
    coordinator::{self, Polled, Prompt, Responded, Submitted, Turn},
};
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio_postgres::{GenericClient, Transaction};

const MAX_TEXT: usize = 20_000;
/// Provider text kept for display: prompt fields and tool previews.
const MAX_PROMPT_TEXT: usize = 4_000;
const MAX_PREVIEW: usize = 2_000;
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
        'autoApprove', t.auto_approve,
        'messages', coalesce((SELECT jsonb_agg(jsonb_build_object(
            'id', m.id, 'seq', m.seq, 'role', m.role, 'text', m.text, 'state', m.state,
            'error', m.error, 'replyTo', m.reply_to, 'adapter', m.adapter,
            'createdAt', m.created_at,
            'approvals', coalesce((SELECT jsonb_agg(jsonb_build_object(
                'id', a.id, 'state', a.state, 'command', a.command,
                'description', a.description, 'choices', to_jsonb(a.choices),
                'choice', a.choice, 'decidedBy', a.decided_by, 'decidedAt', a.decided_at,
                'error', a.error, 'createdAt', a.created_at) ORDER BY a.created_at, a.id)
                FROM conversation_approval a WHERE a.message_id = m.id), '[]'::jsonb),
            'tools', coalesce((SELECT jsonb_agg(jsonb_build_object(
                'id', c.id, 'tool', c.tool, 'input', c.input_preview,
                'output', c.output_preview, 'state', c.state, 'durationMs', c.duration_ms)
                ORDER BY c.provider_run_id, c.started_seq)
                FROM conversation_tool_call c WHERE c.message_id = m.id), '[]'::jsonb))
            ORDER BY m.seq)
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
    #[serde(default)]
    auto_approve: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Branch {
    title: String,
    #[serde(default)]
    source_message_id: Option<String>,
    #[serde(default)]
    auto_approve: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Autonomy {
    auto_approve: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decide {
    choice: String,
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
        "conversation.autonomy" => autonomy(&tx, target, parse(body)?).await?,
        "conversation.approve" => decide(&tx, target, parse(body)?).await?,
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
            "INSERT INTO conversation_thread(workspace_id, kind, title, auto_approve)
             SELECT id, 'primary', 'Home', $1 FROM local_workspace RETURNING id",
            &[&cmd.auto_approve],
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
            "INSERT INTO conversation_thread(workspace_id, kind, title, source_thread_id, source_seq,
                                             auto_approve)
             SELECT id, 'dedicated', $1, $2, $3, $4 FROM local_workspace RETURNING id",
            &[&title, &source, &seq, &cmd.auto_approve],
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

/// Switch a thread between asking the owner and answering prompts automatically. Turning
/// it on also approves (`once`) the prompts already waiting in that thread.
async fn autonomy(tx: &Transaction<'_>, thread: &str, cmd: Autonomy) -> Result<Value> {
    let (_, archived) = locked_thread(tx, thread).await?;
    if archived {
        return Err(conflict("archived_thread"));
    }
    tx.execute(
        "UPDATE conversation_thread SET auto_approve = $2 WHERE id = $1",
        &[&thread, &cmd.auto_approve],
    )
    .await?;
    if cmd.auto_approve {
        let ids: Vec<String> = tx
            .query(
                "SELECT a.id FROM conversation_approval a
                 JOIN conversation_message m ON m.id = a.message_id
                 WHERE m.thread_id = $1 AND a.state = 'pending' AND 'once' = ANY (a.choices)
                 FOR UPDATE OF a",
                &[&thread],
            )
            .await?
            .into_iter()
            .map(|r| r.get(0))
            .collect();
        for id in ids {
            record_decision(tx, &id, "once", "auto").await?;
        }
    }
    Ok(json!({"thread": thread_doc(tx, thread).await?}))
}

/// The owner's answer to one approval prompt. It is bound to that prompt; a prompt that was
/// already decided or that the coordinator stopped waiting for cannot be answered again.
async fn decide(tx: &Transaction<'_>, approval: &str, cmd: Decide) -> Result<Value> {
    if !coordinator::CHOICES.contains(&cmd.choice.as_str()) {
        return Err(invalid());
    }
    let row = tx
        .query_opt(
            "SELECT m.thread_id, a.state, $2 = ANY (a.choices)
             FROM conversation_approval a
             JOIN conversation_message m ON m.id = a.message_id
             JOIN conversation_thread t ON t.id = m.thread_id
             JOIN local_workspace w ON w.id = t.workspace_id
             WHERE a.id = $1 FOR UPDATE OF a",
            &[&approval, &cmd.choice],
        )
        .await?
        .ok_or_else(missing)?;
    let thread: String = row.get(0);
    if row.get::<_, &str>(1) != "pending" {
        return Err(conflict("approval_not_pending"));
    }
    if !row.get::<_, bool>(2) {
        return Err(invalid());
    }
    record_decision(tx, approval, &cmd.choice, "owner").await?;
    Ok(json!({"thread": thread_doc(tx, &thread).await?}))
}

/// Store a decision for the dispatcher to relay, and make the asking run due now.
async fn record_decision(
    c: &impl GenericClient,
    approval: &str,
    choice: &str,
    by: &str,
) -> std::result::Result<(), tokio_postgres::Error> {
    c.execute(
        "WITH a AS (
             UPDATE conversation_approval SET state = 'answering', choice = $2, decided_by = $3,
                 decided_at = clock_timestamp(), error = NULL
             WHERE id = $1 AND state = 'pending' RETURNING message_id)
         UPDATE conversation_message SET next_attempt_at = clock_timestamp()
         WHERE id IN (SELECT message_id FROM a) AND state = 'delivering'",
        &[&approval, &choice, &by],
    )
    .await?;
    Ok(())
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
                     activity_seq = CASE WHEN provider_run_id IS DISTINCT FROM $2
                                         THEN -1 ELSE activity_seq END,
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

/// Relay decided approvals of this run. Returns whether an answer was accepted, so the
/// caller polls again sooner.
async fn relay_decisions(
    adapter: &coordinator::Adapter,
    c: &impl GenericClient,
    m: &Claimed,
    run: &str,
) -> crate::Result<bool> {
    let rows = c
        .query(
            "SELECT id, provider_prompt_id, provider_generation, choice
             FROM conversation_approval
             WHERE message_id = $1 AND provider_run_id = $2 AND state = 'answering'
             ORDER BY created_at, id",
            &[&m.id, &run],
        )
        .await?;
    let mut accepted = false;
    for row in rows {
        let id: String = row.get(0);
        let prompt = Prompt {
            id: row.get(1),
            generation: row.get(2),
            command: String::new(),
            description: String::new(),
            choices: Vec::new(),
        };
        let choice: String = row.get(3);
        let (state, error) = match adapter.respond(run, &prompt, &choice).await {
            Responded::Accepted => {
                accepted = true;
                ("answered", None)
            }
            Responded::Gone(_) => (
                "expired",
                Some("The coordinator was no longer waiting for this decision.".to_owned()),
            ),
            Responded::Retry(reason) => ("answering", Some(reason)),
            Responded::Rejected(reason) => ("failed", Some(reason)),
        };
        c.execute(
            "UPDATE conversation_approval SET state = $2, error = $3
             WHERE id = $1 AND state = 'answering'",
            &[&id, &state, &error],
        )
        .await?;
    }
    Ok(accepted)
}

fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max - 1).collect();
    out.push('…');
    out
}

/// Copy new tool events of the run. Each event advances the message's event sequence in
/// the same transaction, so a replayed or duplicated event changes nothing.
async fn record_activity(
    adapter: &coordinator::Adapter,
    c: &mut tokio_postgres::Client,
    m: &Claimed,
    run: &str,
) -> crate::Result<()> {
    let after: i64 = c
        .query_one(
            "SELECT activity_seq FROM conversation_message WHERE id = $1",
            &[&m.id],
        )
        .await?
        .get(0);
    for e in adapter.events(run, after).await {
        let tx = c.transaction().await?;
        let advanced = tx
            .execute(
                "UPDATE conversation_message SET activity_seq = $2
                 WHERE id = $1 AND activity_seq < $2 AND provider_run_id = $3",
                &[&m.id, &e.seq, &run],
            )
            .await?;
        if advanced == 1 {
            let tool = clip(e.tool.trim(), 200);
            let tool = if tool.is_empty() { "tool".into() } else { tool };
            let preview = clip(&e.preview, MAX_PREVIEW);
            if e.started {
                tx.execute(
                    "INSERT INTO conversation_tool_call(message_id, provider_run_id, started_seq,
                                                        call_id, tool, input_preview)
                     VALUES ($1, $2, $3, $4, $5, $6)
                     ON CONFLICT (provider_run_id, started_seq) DO NOTHING",
                    &[&m.id, &run, &e.seq, &e.call_id, &tool, &preview],
                )
                .await?;
            } else {
                let state = if e.error { "error" } else { "ok" };
                // Match the start by call id; without one, the oldest open call of that tool.
                let updated = tx
                    .execute(
                        "UPDATE conversation_tool_call SET state = $4, output_preview = $5,
                             duration_ms = $6
                         WHERE id = (SELECT id FROM conversation_tool_call
                             WHERE message_id = $1 AND provider_run_id = $2 AND state = 'running'
                               AND (call_id = $3 OR ($3::text IS NULL AND tool = $7))
                             ORDER BY started_seq LIMIT 1)",
                        &[
                            &m.id,
                            &run,
                            &e.call_id,
                            &state,
                            &preview,
                            &e.duration_ms,
                            &tool,
                        ],
                    )
                    .await?;
                if updated == 0 {
                    // The start was not seen (replay truncated); keep the finished call anyway.
                    tx.execute(
                        "INSERT INTO conversation_tool_call(message_id, provider_run_id,
                             started_seq, call_id, tool, output_preview, state, duration_ms)
                         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                         ON CONFLICT (provider_run_id, started_seq) DO NOTHING",
                        &[
                            &m.id,
                            &run,
                            &e.seq,
                            &e.call_id,
                            &tool,
                            &preview,
                            &state,
                            &e.duration_ms,
                        ],
                    )
                    .await?;
                }
            }
        }
        tx.commit().await?;
    }
    Ok(())
}

/// Record the prompts a run waits on. Earlier prompts of the run that are no longer
/// reported expire; in an autonomous thread a new prompt is approved once automatically.
async fn record_prompts(
    c: &mut tokio_postgres::Client,
    m: &Claimed,
    run: &str,
    prompts: &[Prompt],
) -> crate::Result<()> {
    let tx = c.transaction().await?;
    // The thread share lock orders this against switching autonomy on, so a prompt
    // recorded concurrently is either seen by that switch or recorded as autonomous.
    let Some(live) = tx
        .query_opt(
            "SELECT t.auto_approve FROM conversation_message m
             JOIN conversation_thread t ON t.id = m.thread_id
             WHERE m.id = $1 AND m.state = 'delivering' AND m.provider_run_id = $2
             FOR UPDATE OF m FOR SHARE OF t",
            &[&m.id, &run],
        )
        .await?
    else {
        return Ok(());
    };
    let auto: bool = live.get(0);
    let ids: Vec<&str> = prompts.iter().map(|p| p.id.as_str()).collect();
    expire_prompts(&tx, &m.id, run, &ids).await?;
    for p in prompts {
        let mut choices: Vec<&str> = p.choices.iter().map(String::as_str).collect();
        if choices.is_empty() {
            choices = vec!["once", "deny"];
        }
        let inserted = tx
            .query_opt(
                "INSERT INTO conversation_approval(message_id, provider_run_id, provider_prompt_id,
                     provider_generation, command, description, choices)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)
                 ON CONFLICT (provider_run_id, provider_prompt_id) DO NOTHING
                 RETURNING id",
                &[
                    &m.id,
                    &run,
                    &p.id,
                    &p.generation,
                    &clip(&p.command, MAX_PROMPT_TEXT),
                    &clip(&p.description, MAX_PROMPT_TEXT),
                    &choices,
                ],
            )
            .await?;
        if auto
            && choices.contains(&"once")
            && let Some(row) = inserted
        {
            record_decision(&tx, row.get(0), "once", "auto").await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

/// Expire undecided prompts of a run except those still waiting. A decision still being
/// relayed expires too: the provider moved on without it.
async fn expire_prompts(
    c: &impl GenericClient,
    message: &str,
    run: &str,
    still_waiting: &[&str],
) -> crate::Result<()> {
    c.execute(
        "UPDATE conversation_approval SET state = 'expired',
             error = 'The coordinator stopped waiting for this decision.'
         WHERE message_id = $1 AND provider_run_id = $2
           AND state IN ('pending', 'answering') AND NOT (provider_prompt_id = ANY ($3))",
        &[&message, &run, &still_waiting],
    )
    .await?;
    Ok(())
}

async fn poll_one(adapter: &coordinator::Adapter, m: &Claimed, run: &str) -> crate::Result<()> {
    let mut c = connect().await?;
    let answered = relay_decisions(adapter, &c, m, run).await?;
    record_activity(adapter, &mut c, m, run).await?;
    let polled = adapter.poll(run).await;
    if !matches!(polled, Polled::WaitingForApproval(_) | Polled::Retry(_)) {
        if !matches!(polled, Polled::Running) {
            // Read the events that arrived before the run settled.
            record_activity(adapter, &mut c, m, run).await?;
        }
        expire_prompts(&c, &m.id, run, &[]).await?;
    }
    match polled {
        Polled::WaitingForApproval(prompts) => {
            record_prompts(&mut c, m, run, &prompts).await?;
            // An automatic decision is relayed on the next tick; otherwise wait for the owner.
            c.execute(
                "UPDATE conversation_message SET next_attempt_at = clock_timestamp() + CASE
                     WHEN EXISTS (SELECT FROM conversation_approval
                         WHERE message_id = $1 AND state = 'answering')
                     THEN interval '0 seconds' ELSE interval '2 seconds' END
                 WHERE id = $1 AND state = 'delivering'",
                &[&m.id],
            )
            .await?;
        }
        Polled::Running => {
            c.execute(
                "UPDATE conversation_message SET
                     state = CASE WHEN delivering_since < clock_timestamp() - make_interval(mins => $2)
                                  THEN 'failed' ELSE state END,
                     error = CASE WHEN delivering_since < clock_timestamp() - make_interval(mins => $2)
                                  THEN 'No reply arrived within two hours.' END,
                     next_attempt_at = clock_timestamp()
                         + CASE WHEN $3 THEN interval '1 second' ELSE interval '2 seconds' END
                 WHERE id = $1 AND state = 'delivering'",
                &[&m.id, &GIVE_UP_RUNNING_MINS, &answered],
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
