//! PC-10 learnings acceptance (L2, L4) against a disposable database.
use super::*;
use crate::knowledge_tests::{http, ok, specialist_on};
use crate::tests::{DB_TEST_LOCK, fresh_migrated_db};
use serde_json::{Value, json};

pub(crate) struct Reset;

impl Drop for Reset {
    fn drop(&mut self) {
        coordinator::uninstall();
        auth::set_mode(auth::Mode::LocalTestStub);
    }
}

const FEEDBACK: &str =
    "When writing a PR, avoid a file-by-file recap. Lead with the user-visible change.";

/// The owner sends a correction to a specialist on its issue; returns `message:<id>`.
pub(crate) async fn owner_feedback(issue: &str, actor: &str, key: &str) -> String {
    let m = ok(
        "POST",
        &format!("issues/{issue}/messages"),
        json!({"idempotencyKey": key, "recipientActorId": actor, "body": FEEDBACK}),
        None,
    )
    .await;
    format!("message:{}", m["message"]["id"].as_str().unwrap())
}

async fn save(tok: &str, feedback: &str) -> Value {
    ok(
        "POST",
        "learnings",
        json!({"feedbackRef": feedback, "trigger": "PR description",
               "avoid": "a file-by-file recap", "preferredAction": "Lead with the user-visible change."}),
        Some(tok),
    )
    .await
}

pub(crate) async fn context(tok: &str, issue: &str, task: &str) -> Value {
    ok(
        "POST",
        "context",
        json!({"issueId": issue, "taskTrigger": task}),
        Some(tok),
    )
    .await["manifest"]
        .clone()
}

async fn pending_decisions() -> usize {
    ok("GET", "decisions", Value::Null, None).await["decisions"]
        .as_array()
        .map_or(0, Vec::len)
}

// L2 acceptance · An inferred durable correction is active at once with zero approvals, applies
// only to relevant runs, and stays disabled when the feedback is replayed.
#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc10_l1_automatic_private_correction() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc10_l1", &lock).await?;
    let _reset = Reset;
    let (actor, tok, issue) = specialist_on("WEB", "Writer").await;
    let feedback = owner_feedback(&issue, &actor, "fb-1").await;
    let decisions_before = pending_decisions().await;

    let saved = save(&tok, &feedback).await;
    assert_eq!(saved["created"], true);
    let learning = &saved["learning"];
    assert_eq!(learning["state"], "active");
    assert_eq!(learning["projectKey"], "WEB");
    let id = learning["id"].as_str().unwrap().to_owned();
    assert_eq!(
        pending_decisions().await,
        decisions_before,
        "no approval request"
    );
    let open = ok("GET", "clarifications", Value::Null, None).await;
    assert_eq!(open["clarifications"], json!([]));

    // The owner sees it immediately in the agent's Learnings panel.
    let panel = ok(
        "GET",
        &format!("learnings?specialist={actor}"),
        Value::Null,
        None,
    )
    .await;
    assert_eq!(panel["learnings"][0]["id"], id.as_str());
    assert_eq!(
        panel["learnings"][0]["current"]["preferredAction"],
        "Lead with the user-visible change."
    );

    // The next relevant run gets it, pinned by version; an unrelated run gets nothing.
    let first = context(&tok, &issue, "Write the PR description for WEB").await;
    assert_eq!(first["learnings"].as_array().unwrap().len(), 1);
    let v1 = first["learnings"][0]["versionId"]
        .as_str()
        .unwrap()
        .to_owned();
    let unrelated = context(&tok, &issue, "Fix a CSS overflow bug").await;
    assert_eq!(unrelated["learnings"], json!([]));
    assert_eq!(unrelated["usedChars"], 0);

    // A tight budget excludes guidance rather than truncating it.
    let tight = ok(
        "POST",
        "context",
        json!({"issueId": issue, "taskTrigger": "PR description", "budgetChars": 10}),
        Some(&tok),
    )
    .await;
    assert_eq!(tight["manifest"]["learnings"], json!([]));

    // Specialists cannot edit their own entries; the owner disables it.
    let (st, _) = http(
        "POST",
        &format!("learnings/{id}/update"),
        json!({"expectedVersion": 1, "state": "disabled"}),
        Some(&tok),
    )
    .await;
    assert_eq!(st, 403);
    let disabled = ok(
        "POST",
        &format!("learnings/{id}/update"),
        json!({"expectedVersion": 1, "state": "disabled"}),
        None,
    )
    .await;
    assert_eq!(disabled["learning"]["state"], "disabled");
    let (st, stale) = http(
        "POST",
        &format!("learnings/{id}/update"),
        json!({"expectedVersion": 1, "state": "active"}),
        None,
    )
    .await;
    assert_eq!((st, stale["error"].as_str()), (409, Some("stale_version")));
    assert_eq!(
        context(&tok, &issue, "PR description").await["learnings"],
        json!([])
    );

    // Replaying the feedback (same canonical reference) keeps it disabled and creates nothing.
    let replay = save(&tok, &feedback).await;
    assert_eq!(replay["created"], false);
    assert_eq!(replay["learning"]["id"], id.as_str());
    assert_eq!(replay["learning"]["state"], "disabled");
    assert_eq!(
        context(&tok, &issue, "PR description").await["learnings"],
        json!([])
    );

    // Owner edits and re-enables: future runs see the new wording, the old manifest keeps v1.
    let edited = ok(
        "POST",
        &format!("learnings/{id}/update"),
        json!({"expectedVersion": 2, "state": "active",
               "preferredAction": "Open with the user-visible change and list tests."}),
        None,
    )
    .await;
    assert_eq!(edited["learning"]["current"]["number"], 2);
    let after = context(&tok, &issue, "PR description").await;
    assert!(
        after["learnings"][0]["text"]
            .as_str()
            .unwrap()
            .contains("list tests")
    );
    assert_ne!(after["learnings"][0]["versionId"], v1.as_str());
    let old = ok(
        "GET",
        &format!("context/{}", first["id"].as_str().unwrap()),
        Value::Null,
        Some(&tok),
    )
    .await;
    assert_eq!(old["manifest"]["learningVersionIds"], json!([v1]));

    // Feedback that is not the owner's, or not reachable by this specialist, grounds nothing.
    let (st, err) = http(
        "POST",
        "learnings",
        json!({"feedbackRef": "review:1", "trigger": "t", "preferredAction": "p"}),
        Some(&tok),
    )
    .await;
    assert_eq!(
        (st, err["error"].as_str()),
        (404, Some("feedback_not_found"))
    );
    let (st, _) = http(
        "POST",
        "learnings",
        json!({"feedbackRef": feedback, "trigger": "t", "preferredAction": "p"}),
        None,
    )
    .await;
    assert_eq!(
        st, 403,
        "the owner does not author a specialist's learnings"
    );
    let count: i64 = connect()
        .await?
        .query_one("SELECT count(*) FROM learning", &[])
        .await?
        .get(0);
    assert_eq!(count, 1);
    Ok(())
}

// L2 acceptance · A peer finds the verified solution but not the correction (search, direct ID,
// manifest); another project sees neither; revoked access stops search and prompt assembly.
#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc10_l2_peer_reads_solution_not_correction() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc10_l2", &lock).await?;
    let _reset = Reset;
    let (backend, b_tok, b_issue) = specialist_on("WEB", "Backend").await;
    let (_frontend, f_tok, f_issue) = specialist_on("WEB", "Frontend").await;
    let (_shop, s_tok, s_issue) = specialist_on("SHOP", "Shopper").await;

    let fb = owner_feedback(&b_issue, &backend, "fb-b").await;
    let learning = save(&b_tok, &fb).await;
    let lid = learning["learning"]["id"].as_str().unwrap().to_owned();
    let b_manifest = context(&b_tok, &b_issue, "PR description").await;
    assert_eq!(b_manifest["learnings"].as_array().unwrap().len(), 1);

    let note = json!({"idempotencyKey": "x1", "issueId": b_issue, "outcome": "verified",
        "summary": "Fixed duplicate imports by deduplicating on the remote issue ID.",
        "evidenceRef": "revision:v2"});
    let rec = ok("POST", "experience", note.clone(), Some(&b_tok)).await;
    assert_eq!(
        ok("POST", "experience", note, Some(&b_tok)).await,
        rec,
        "replay"
    );
    ok(
        "POST",
        "experience",
        json!({"idempotencyKey": "x2", "issueId": b_issue, "outcome": "attempted",
               "summary": "Tried retrying imports; duplicates remained."}),
        Some(&b_tok),
    )
    .await;

    // The frontend agent finds the verified solution first, with author, outcome and source.
    let found = ok(
        "POST",
        "experience/search",
        json!({"issueId": f_issue, "terms": ["duplicate"]}),
        Some(&f_tok),
    )
    .await;
    let notes = found["experience"].as_array().unwrap();
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0]["outcome"], "verified");
    assert_eq!(notes[0]["authorName"], "Backend");
    assert!(
        notes[0]["sourceIssueKey"]
            .as_str()
            .unwrap()
            .starts_with("WEB-")
    );
    assert!(!found.to_string().contains("file-by-file"));

    // The correction is unreachable for the peer through every path.
    for path in [
        format!("learnings/{lid}"),
        format!("learnings?specialist={backend}"),
        format!("context/{}", b_manifest["id"].as_str().unwrap()),
    ] {
        let (st, body) = http("GET", &path, Value::Null, Some(&f_tok)).await;
        assert_eq!(st, 404, "{path}: {body}");
    }
    let f_ctx = context(&f_tok, &f_issue, "PR description").await;
    assert_eq!(f_ctx["learnings"], json!([]));
    let events = ok("GET", "events?limit=500", Value::Null, None).await;
    assert!(!events.to_string().contains("user-visible"));

    // Another project sees neither, and cannot borrow a WEB issue as context.
    let shop = ok(
        "POST",
        "experience/search",
        json!({"issueId": s_issue}),
        Some(&s_tok),
    )
    .await;
    assert_eq!(shop["experience"], json!([]));
    let (st, _) = http(
        "POST",
        "experience/search",
        json!({"issueId": f_issue}),
        Some(&s_tok),
    )
    .await;
    assert_eq!(st, 403);

    // Revoke the backend's issue access: neither search nor prompt assembly works there.
    ok(
        "POST",
        &format!("issues/{b_issue}/access/revoke"),
        json!({"idempotencyKey": "rv-b", "actorId": backend}),
        None,
    )
    .await;
    for (path, body) in [
        (
            "context",
            json!({"issueId": b_issue, "taskTrigger": "PR description"}),
        ),
        ("experience/search", json!({"issueId": b_issue})),
    ] {
        let (st, _) = http("POST", path, body, Some(&b_tok)).await;
        assert_eq!(st, 403, "{path}");
    }
    // The owner still sees everything in the agent panel.
    let panel = ok(
        "GET",
        &format!("learnings?specialist={backend}"),
        Value::Null,
        None,
    )
    .await;
    assert_eq!(panel["learnings"].as_array().unwrap().len(), 1);
    Ok(())
}
