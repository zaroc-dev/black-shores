use super::*;
use crate::{
    coordinator::{FakeState, fake},
    tests::{DB_TEST_LOCK, call, fresh_migrated_db, get, post},
};
use serde_json::{Value, json};

struct AdapterGuard;

impl Drop for AdapterGuard {
    fn drop(&mut self) {
        coordinator::uninstall();
        *fake().lock().unwrap() = FakeState::default();
    }
}

fn use_fake() -> AdapterGuard {
    *fake().lock().unwrap() = FakeState::default();
    coordinator::install(coordinator::Settings {
        name: "Shorekeeper".into(),
        adapter: Some(coordinator::Adapter::Fake),
    });
    AdapterGuard
}

fn thread<'a>(list: &'a Value, id: &str) -> &'a Value {
    list["threads"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
        .unwrap_or_else(|| panic!("thread {id} missing"))
}

fn messages(t: &Value) -> Vec<(String, String, String)> {
    t["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["role"].as_str().unwrap().to_owned(),
                m["text"].as_str().unwrap().to_owned(),
                m["state"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

async fn send(thread: &str, key: &str, text: &str) -> Value {
    post(
        &format!("conversations/{thread}/messages"),
        json!({"idempotencyKey": key, "text": text}),
    )
    .await
}

async fn drain() {
    for _ in 0..20 {
        if !conversations::dispatch().await.unwrap() {
            return;
        }
        // Make every scheduled retry or poll due immediately.
        connect()
            .await
            .unwrap()
            .execute(
                "UPDATE conversation_message SET next_attempt_at = clock_timestamp()
                 WHERE state IN ('queued', 'delivering')",
                &[],
            )
            .await
            .unwrap();
    }
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn conversation_delivery_replay_and_reset() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("conversations", &lock).await?;

    // Fixture transcripts come from the database in fixture mode; no coordinator is
    // configured, so a message cannot be accepted and nothing claims to be live.
    let list = get("conversations").await;
    assert_eq!(list["primaryId"], "primary");
    assert_eq!(list["coordinator"]["configured"], false);
    assert_eq!(list["coordinator"]["live"], false);
    assert_eq!(
        messages(thread(&list, "primary"))[1],
        (
            "coordinator".into(),
            "Two layout choices need your review.".into(),
            "received".into()
        )
    );
    let refused = call(
        "conversations/primary/messages",
        json!({"idempotencyKey":"k0","text":"hello"}),
        409,
    )
    .await;
    assert_eq!(refused["error"], "coordinator_unavailable");

    let _adapter = use_fake();
    // Validation: blank text, unknown fields and non-owner actors are refused.
    call(
        "conversations/primary/messages",
        json!({"idempotencyKey":"k1","text":"   "}),
        400,
    )
    .await;
    call(
        "conversations/primary/messages",
        json!({"idempotencyKey":"k1","text":"hi","actor":"specialist"}),
        400,
    )
    .await;
    assert!(
        conversations::submit(
            "specialist",
            "conversation.send",
            "primary",
            json!({"idempotencyKey":"k1","text":"hi"})
        )
        .await
        .is_err()
    );

    // Sending only queues; the dispatcher delivers and stores the reply on the thread.
    let sent = send("primary", "k1", "What is blocked?").await;
    let message_id = sent["messageId"].as_str().unwrap().to_owned();
    assert_eq!(messages(&sent["thread"]).last().unwrap().2, "queued");
    assert!(fake().lock().unwrap().submissions.is_empty());
    // An exact retry replays; the same key with another body conflicts.
    assert_eq!(send("primary", "k1", "What is blocked?").await, sent);
    let changed = call(
        "conversations/primary/messages",
        json!({"idempotencyKey":"k1","text":"Something else"}),
        409,
    )
    .await;
    assert_eq!(changed["error"], "idempotency_conflict");
    drain().await;
    let list = get("conversations").await;
    let primary = messages(thread(&list, "primary"));
    assert_eq!(primary.len(), 4);
    assert_eq!(primary[2].2, "delivered");
    assert_eq!(primary[3].0, "coordinator");
    assert!(primary[3].1.contains("fixture-primary: What is blocked?"));
    assert_eq!(
        thread(&list, "primary")["messages"][3]["replyTo"],
        message_id.as_str()
    );
    assert_eq!(fake().lock().unwrap().submissions.len(), 1);

    // A lost acknowledgement (crash after submit) resubmits with the same key: the
    // coordinator returns the original run and the work does not run twice.
    send("primary", "k2", "Second question").await;
    conversations::dispatch().await?;
    let db = connect().await?;
    db.execute(
        "UPDATE conversation_message SET state = 'delivering', provider_run_id = NULL,
             next_attempt_at = clock_timestamp()
         WHERE text = 'Second question'",
        &[],
    )
    .await?;
    db.execute(
        "DELETE FROM conversation_message WHERE reply_to =
            (SELECT id FROM conversation_message WHERE text = 'Second question')",
        &[],
    )
    .await
    .ok();
    drain().await;
    assert_eq!(fake().lock().unwrap().submissions.len(), 2);
    let replies: i64 = db
        .query_one(
            "SELECT count(*) FROM conversation_message WHERE reply_to =
                (SELECT id FROM conversation_message WHERE text = 'Second question')",
            &[],
        )
        .await?
        .get(0);
    assert_eq!(replies, 1);

    // Messages of one thread are delivered in order, one at a time.
    fake().lock().unwrap().held = true;
    send("primary", "k3", "Slow one [slow]").await;
    send("primary", "k4", "After the slow one").await;
    drain().await;
    let list = get("conversations").await;
    let states: Vec<String> = messages(thread(&list, "primary"))
        .into_iter()
        .skip(6)
        .map(|m| m.2)
        .collect();
    assert_eq!(states, ["delivering", "queued"]);

    // /new archives the primary without invoking a model; a stale tab is refused.
    let stale = call(
        "conversations/new",
        json!({"idempotencyKey":"n0","expectedPrimaryId":"layout"}),
        409,
    )
    .await;
    assert_eq!(stale["error"], "stale_primary");
    assert_eq!(stale["currentPrimaryId"], "primary");
    let submissions = fake().lock().unwrap().submissions.len();
    let reset = post(
        "conversations/new",
        json!({"idempotencyKey":"n1","expectedPrimaryId":"primary"}),
    )
    .await;
    assert_eq!(fake().lock().unwrap().submissions.len(), submissions);
    let new_primary = reset["primaryId"].as_str().unwrap().to_owned();
    assert_ne!(new_primary, "primary");
    assert_eq!(reset["thread"]["messages"], json!([]));
    let list = get("conversations").await;
    assert_eq!(list["primaryId"], new_primary.as_str());
    assert!(thread(&list, "primary")["archivedAt"].is_string());
    assert_eq!(thread(&list, "primary")["title"], "What is pending?");
    let archived = call(
        "conversations/primary/messages",
        json!({"idempotencyKey":"k5","text":"late"}),
        409,
    )
    .await;
    assert_eq!(archived["error"], "archived_thread");

    // The late reply and the queued message still belong to the archived thread.
    fake().lock().unwrap().held = false;
    drain().await;
    let list = get("conversations").await;
    let old = messages(thread(&list, "primary"));
    assert_eq!(old.len(), 10);
    assert!(old.iter().all(|m| m.2 == "delivered" || m.2 == "received"));
    assert_eq!(thread(&list, &new_primary)["messages"], json!([]));

    // The new primary has a fresh provider session.
    send(&new_primary, "k6", "Fresh start").await;
    drain().await;
    let sessions: Vec<String> = fake()
        .lock()
        .unwrap()
        .submissions
        .iter()
        .map(|s| s.0.clone())
        .collect();
    assert_eq!(sessions.first().unwrap(), "fixture-primary");
    assert!(sessions.last().unwrap().starts_with("blackshores-"));
    Ok(())
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn conversation_failures_branches_and_outage() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("conversation_failures", &lock).await?;
    let _adapter = use_fake();
    let db = connect().await?;

    // A failed run is reported honestly, never replaced by a canned reply.
    send("primary", "f1", "Break [fail]").await;
    drain().await;
    let list = get("conversations").await;
    let failed = thread(&list, "primary")["messages"].as_array().unwrap()[2].clone();
    assert_eq!(failed["state"], "failed");
    assert!(failed["error"].as_str().unwrap().contains("fake failure"));
    assert_eq!(
        thread(&list, "primary")["messages"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    send("primary", "f2", "Refuse [reject]").await;
    drain().await;
    let list = get("conversations").await;
    assert_eq!(thread(&list, "primary")["messages"][3]["state"], "failed");

    // An outage keeps the message queued with the reason, then delivers once reachable.
    fake().lock().unwrap().offline = true;
    conversations::refresh_health().await;
    assert_eq!(get("conversations").await["coordinator"]["online"], false);
    send("primary", "o1", "While offline").await;
    drain().await;
    let list = get("conversations").await;
    let waiting = &thread(&list, "primary")["messages"][4];
    assert_eq!(waiting["state"], "queued");
    assert_eq!(waiting["error"], "the coordinator is unreachable");
    // After the give-up window it fails, and an explicit retry delivers it.
    db.execute(
        "UPDATE conversation_message SET delivering_since = now() - interval '31 minutes'
         WHERE text = 'While offline'",
        &[],
    )
    .await?;
    db.execute(
        "UPDATE conversation_message SET state = 'delivering' WHERE text = 'While offline'",
        &[],
    )
    .await?;
    drain().await;
    let list = get("conversations").await;
    let gave_up = thread(&list, "primary")["messages"][4].clone();
    assert_eq!(gave_up["state"], "failed");
    fake().lock().unwrap().offline = false;
    conversations::refresh_health().await;
    assert_eq!(get("conversations").await["coordinator"]["online"], true);
    let id = gave_up["id"].as_str().unwrap();
    post(
        &format!("messages/{id}/retry"),
        json!({"idempotencyKey":"r1"}),
    )
    .await;
    let again = call(
        &format!("messages/{id}/retry"),
        json!({"idempotencyKey":"r2"}),
        409,
    )
    .await;
    assert_eq!(again["error"], "not_failed");
    drain().await;
    let list = get("conversations").await;
    let msgs = messages(thread(&list, "primary"));
    assert_eq!(msgs[4].2, "delivered");
    assert!(msgs.last().unwrap().1.contains("While offline"));

    // Continue in a dedicated thread from the fixture question: its first turn carries
    // the source history up to that message, later turns use the new session only.
    let source = thread(&list, "primary")["messages"][1]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let branch = post(
        "conversations/primary/branch",
        json!({"idempotencyKey":"b1","title":"Layout follow-up","sourceMessageId":source}),
    )
    .await;
    let branch_id = branch["thread"]["id"].as_str().unwrap().to_owned();
    assert_eq!(branch["thread"]["kind"], "dedicated");
    assert_eq!(branch["thread"]["sourceThreadId"], "primary");
    call(
        "conversations/layout/branch",
        json!({"idempotencyKey":"b2","title":"Wrong","sourceMessageId":source}),
        400,
    )
    .await;
    send(&branch_id, "b-1", "Continue here").await;
    drain().await;
    send(&branch_id, "b-2", "And again").await;
    drain().await;
    let subs = fake().lock().unwrap().submissions.clone();
    let tail: Vec<usize> = subs.iter().rev().take(2).map(|s| s.2).collect();
    assert_eq!(tail, [0, 2]);
    assert_ne!(subs.last().unwrap().0, "fixture-primary");
    Ok(())
}

fn last_owner(list: &Value, thread_id: &str) -> Value {
    thread(list, thread_id)["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|m| m["role"] == "owner")
        .unwrap()
        .clone()
}

async fn decide(approval: &Value, key: &str, choice: &str, status: u16) -> Value {
    call(
        &format!(
            "conversation-approvals/{}/decide",
            approval["id"].as_str().unwrap()
        ),
        json!({"idempotencyKey": key, "choice": choice}),
        status,
    )
    .await
}

#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn conversation_approvals_autonomy_and_activity() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("conversation_approvals", &lock).await?;
    let _adapter = use_fake();

    // A run that asks for approval stays in flight and shows the prompt; tool events are
    // recorded once however often the run is polled.
    send("primary", "a1", "Clean up [approve] [tools]").await;
    drain().await;
    drain().await;
    let list = get("conversations").await;
    assert_eq!(thread(&list, "primary")["autoApprove"], false);
    let asked = last_owner(&list, "primary");
    assert_eq!(asked["state"], "delivering");
    let approval = asked["approvals"][0].clone();
    assert_eq!(asked["approvals"].as_array().unwrap().len(), 1);
    assert_eq!(approval["state"], "pending");
    assert_eq!(approval["command"], "rm -rf build/");
    // `always` would change the coordinator's permanent allowlist: never offered.
    assert_eq!(approval["choices"], json!(["once", "session", "deny"]));
    let tools = asked["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["tool"], "terminal");
    assert_eq!(tools[0]["input"], "ls -la");
    assert_eq!(tools[0]["output"], "total 0");
    assert_eq!(tools[0]["state"], "ok");
    assert_eq!(tools[0]["durationMs"], 1250);

    // Only the owner decides, only with a relayed choice.
    decide(&approval, "d0", "always", 400).await;
    let id = approval["id"].as_str().unwrap();
    assert!(
        conversations::submit(
            "specialist",
            "conversation.approve",
            id,
            json!({"idempotencyKey":"d1","choice":"once"})
        )
        .await
        .is_err()
    );
    call(
        "conversation-approvals/nope/decide",
        json!({"idempotencyKey":"d1","choice":"once"}),
        404,
    )
    .await;

    // A decision is stored, replayed exactly, and cannot be made twice.
    let decided = decide(&approval, "d1", "once", 200).await;
    let pending = last_owner(&as_list(&decided["thread"]), "primary");
    assert_eq!(pending["approvals"][0]["state"], "answering");
    assert_eq!(pending["approvals"][0]["decidedBy"], "owner");
    assert_eq!(decide(&approval, "d1", "once", 200).await, decided);
    let twice = decide(&approval, "d2", "deny", 409).await;
    assert_eq!(twice["error"], "approval_not_pending");
    assert!(fake().lock().unwrap().answers.is_empty());

    // The dispatcher relays it once to the exact prompt, then the reply arrives.
    drain().await;
    let list = get("conversations").await;
    let done = last_owner(&list, "primary");
    assert_eq!(done["state"], "delivered");
    assert_eq!(done["approvals"][0]["state"], "answered");
    assert_eq!(done["approvals"][0]["choice"], "once");
    let answers = fake().lock().unwrap().answers.clone();
    assert_eq!(answers.len(), 1);
    assert!(answers[0].1.ends_with("-prompt") && answers[0].2 == "once");
    assert!(
        messages(thread(&list, "primary"))
            .last()
            .unwrap()
            .1
            .starts_with("Approved (once)")
    );

    // Deny is relayed as deny.
    send("primary", "a2", "Again [approve]").await;
    drain().await;
    let approval = last_owner(&get("conversations").await, "primary")["approvals"][0].clone();
    decide(&approval, "d3", "deny", 200).await;
    drain().await;
    let list = get("conversations").await;
    assert_eq!(
        last_owner(&list, "primary")["approvals"][0]["state"],
        "answered"
    );
    assert_eq!(
        messages(thread(&list, "primary")).last().unwrap().1,
        "Understood, I did not run it."
    );

    // A prompt the coordinator stopped waiting for expires and cannot be answered.
    send("primary", "a3", "Late [approve]").await;
    drain().await;
    let approval = last_owner(&get("conversations").await, "primary")["approvals"][0].clone();
    fake().lock().unwrap().expired = true;
    drain().await;
    let list = get("conversations").await;
    assert_eq!(
        last_owner(&list, "primary")["approvals"][0]["state"],
        "expired"
    );
    assert_eq!(
        decide(&approval, "d4", "once", 409).await["error"],
        "approval_not_pending"
    );

    // A decision made just as the coordinator gave up is reported as not applied.
    fake().lock().unwrap().expired = false;
    send("primary", "a4", "Race [approve]").await;
    drain().await;
    let approval = last_owner(&get("conversations").await, "primary")["approvals"][0].clone();
    decide(&approval, "d5", "once", 200).await;
    fake().lock().unwrap().expired = true;
    drain().await;
    let raced = last_owner(&get("conversations").await, "primary")["approvals"][0].clone();
    assert_eq!(raced["state"], "expired");
    assert_eq!(raced["choice"], "once");
    assert!(
        raced["error"]
            .as_str()
            .unwrap()
            .contains("no longer waiting")
    );
    fake().lock().unwrap().expired = false;

    // Autonomous thread: prompts are approved once automatically and recorded as such.
    let on = post(
        "conversations/primary/autonomy",
        json!({"idempotencyKey":"y1","autoApprove":true}),
    )
    .await;
    assert_eq!(on["thread"]["autoApprove"], true);
    call(
        "conversations/primary/autonomy",
        json!({"idempotencyKey":"y1b","autoApprove":"yes"}),
        400,
    )
    .await;
    send("primary", "a5", "Go [approve]").await;
    drain().await;
    let list = get("conversations").await;
    let auto = last_owner(&list, "primary");
    assert_eq!(auto["state"], "delivered");
    assert_eq!(auto["approvals"][0]["state"], "answered");
    assert_eq!(auto["approvals"][0]["decidedBy"], "auto");
    assert_eq!(auto["approvals"][0]["choice"], "once");

    // Switching autonomy on approves what is already waiting in that thread only.
    post(
        "conversations/primary/autonomy",
        json!({"idempotencyKey":"y2","autoApprove":false}),
    )
    .await;
    let other = post(
        "conversations/primary/branch",
        json!({"idempotencyKey":"b1","title":"Side work"}),
    )
    .await["thread"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    send("primary", "a6", "Wait [approve]").await;
    send(&other, "a7", "Elsewhere [approve]").await;
    drain().await;
    let switched = post(
        "conversations/primary/autonomy",
        json!({"idempotencyKey":"y3","autoApprove":true}),
    )
    .await;
    let waiting = last_owner(&as_list(&switched["thread"]), "primary");
    assert_eq!(waiting["approvals"][0]["state"], "answering");
    assert_eq!(waiting["approvals"][0]["decidedBy"], "auto");
    drain().await;
    let list = get("conversations").await;
    assert_eq!(
        last_owner(&list, "primary")["approvals"][0]["state"],
        "answered"
    );
    assert_eq!(
        last_owner(&list, &other)["approvals"][0]["state"],
        "pending"
    );

    // Threads can start autonomous; archived threads cannot change.
    let started = post(
        "conversations/primary/branch",
        json!({"idempotencyKey":"b2","title":"Unattended","autoApprove":true}),
    )
    .await;
    assert_eq!(started["thread"]["autoApprove"], true);
    let fresh = post(
        "conversations/new",
        json!({"idempotencyKey":"n1","expectedPrimaryId":"primary","autoApprove":true}),
    )
    .await;
    assert_eq!(fresh["thread"]["autoApprove"], true);
    let archived = call(
        "conversations/primary/autonomy",
        json!({"idempotencyKey":"y4","autoApprove":false}),
        409,
    )
    .await;
    assert_eq!(archived["error"], "archived_thread");
    // A prompt left in the archived thread can still be answered there.
    let left = last_owner(&get("conversations").await, &other)["approvals"][0].clone();
    decide(&left, "d6", "session", 200).await;
    drain().await;
    assert_eq!(
        last_owner(&get("conversations").await, &other)["approvals"][0]["state"],
        "answered"
    );

    // A retried run reads its own events from the start.
    let fresh_id = fresh["primaryId"].as_str().unwrap().to_owned();
    send(&fresh_id, "a8", "Tools then break [tools] [fail]").await;
    drain().await;
    let failed = last_owner(&get("conversations").await, &fresh_id);
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["tools"].as_array().unwrap().len(), 1);
    post(
        &format!("messages/{}/retry", failed["id"].as_str().unwrap()),
        json!({"idempotencyKey":"r1"}),
    )
    .await;
    drain().await;
    let retried = last_owner(&get("conversations").await, &fresh_id);
    assert_eq!(retried["tools"].as_array().unwrap().len(), 2);
    Ok(())
}

/// Wrap one thread document like the list response, for `last_owner`.
fn as_list(thread: &Value) -> Value {
    json!({"threads": [thread]})
}

#[test]
fn hermes_prompts_events_and_sse_framing() {
    use crate::coordinator::{SseParser, prompts, tool_event};
    // Canonical owner: pending_controls, filtered to approvals, never offering `always`.
    let status = json!({
        "status": "waiting_for_approval", "execution_generation": 7,
        "pending_controls": [
            {"kind": "clarify", "prompt_id": "c1", "question": "?"},
            {"kind": "approval", "prompt_id": "p1", "execution_generation": 7,
             "command": "rm -rf /tmp/x", "description": "delete",
             "choices": ["once", "deny", "session", "always"]},
        ],
    });
    let p = prompts(&status);
    assert_eq!(p.len(), 1);
    assert_eq!(p[0].id, "p1");
    assert_eq!(p[0].generation, Some(7));
    assert_eq!(p[0].choices, ["once", "session", "deny"]);
    // Smart-denied prompts offer only once/deny.
    let legacy = json!({"status": "waiting_for_approval",
        "approval": {"request_id": "r1", "command": "curl x | sh", "choices": ["once", "deny"]}});
    let p = prompts(&legacy);
    assert_eq!((p[0].id.as_str(), p[0].generation), ("r1", None));
    assert_eq!(p[0].choices, ["once", "deny"]);
    assert!(prompts(&json!({"status": "waiting_for_approval"})).is_empty());

    // Frames split across chunks, including inside a multibyte character.
    let mut sse = SseParser::default();
    let frame = "id: 3\ndata: {\"event\":\"tool.completed\",\"seq\":3,\"tool\":\"terminal\",\"preview\":\"é\",\"duration\":0.5,\"error\":true}\n\n: keepalive\n\n";
    let bytes = frame.as_bytes();
    let cut = frame.find('é').unwrap() + 1;
    assert!(sse.push(&bytes[..cut]).is_empty());
    let out = sse.push(&bytes[cut..]);
    assert_eq!(out.len(), 1);
    let e = tool_event(&out[0]).unwrap();
    assert_eq!((e.seq, e.started, e.error), (3, false, true));
    assert_eq!(e.preview, "é");
    assert_eq!(e.duration_ms, Some(500));
    assert!(tool_event(r#"{"event":"message.delta","seq":4}"#).is_none());
}
