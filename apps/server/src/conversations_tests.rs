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
