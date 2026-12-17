//! PC-10 reviewed skill drafts (L3, L4) against a disposable database.
use super::*;
use crate::knowledge_tests::{http, ok, specialist_on};
use crate::learnings_tests::{Reset, context, owner_feedback};
use crate::tests::{DB_TEST_LOCK, fresh_migrated_db};
use serde_json::{Value, json};

fn propose(key: &str, trigger: &str, refs: &[&str]) -> Value {
    json!({"key": key, "trigger": trigger, "evidenceRefs": refs,
           "instructions": "Prepare a PR description from the diff: impact first, then tests and gaps."})
}

async fn drafts() -> Vec<Value> {
    ok("GET", "skills/drafts", Value::Null, None).await["drafts"]
        .as_array()
        .unwrap()
        .clone()
}

// L3/L4 acceptance · One editable draft across canonical feedback; stale approval rejected;
// only runs after approval see the edited wording; unrelated and other-project runs see none.
#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc10_s1_skill_draft_exact_review_and_pinned_context() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc10_s1", &lock).await?;
    let _reset = Reset;
    let (writer, tok, issue) = specialist_on("WEB", "Writer").await;
    let (_shop, s_tok, s_issue) = specialist_on("SHOP", "Shopper").await;
    let fb1 = owner_feedback(&issue, &writer, "f1").await;
    let fb2 = owner_feedback(&issue, &writer, "f2").await;
    let t = Some(tok.as_str());

    // The same feedback repeated (mirrored surfaces, retries) counts once.
    let (st, err) = http(
        "POST",
        "skills/drafts",
        propose("pr-description", "PR description", &[&fb1, &fb1]),
        t,
    )
    .await;
    assert_eq!(st, 409);
    assert_eq!(err["error"], "insufficient_evidence");
    assert_eq!(err["distinctFeedback"], 1);

    let first = ok(
        "POST",
        "skills/drafts",
        propose("pr-description", "PR description", &[&fb1, &fb2]),
        t,
    )
    .await;
    assert_eq!(first["status"], "drafted");
    let id = first["draft"]["id"].as_str().unwrap().to_owned();
    let d1 = first["draft"]["current"]["digest"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(first["draft"]["evidence"].as_array().unwrap().len(), 2);
    // Retries and a differently named proposal for the same trigger reuse the one draft.
    let again = ok(
        "POST",
        "skills/drafts",
        propose("pr-description", "PR description", &[&fb2, &fb1]),
        t,
    )
    .await;
    assert_eq!(
        (again["status"].as_str(), again["draft"]["id"].as_str()),
        (Some("existing"), Some(id.as_str()))
    );
    let other = ok(
        "POST",
        "skills/drafts",
        propose("pr-writer", "pr description", &[&fb1]),
        t,
    )
    .await;
    assert_eq!(other["draft"]["id"], id.as_str());
    assert_eq!(drafts().await.len(), 1);
    let (st, _) = http("GET", "skills/drafts", Value::Null, t).await;
    assert_eq!(st, 403, "specialists cannot browse drafts");

    // Drafts stay out of runtime selection.
    let before = context(&tok, &issue, "Write the PR description").await;
    assert_eq!(before["skills"], json!([]));

    // The owner edits while another tab still shows d1; approving d1 is refused.
    let revised = ok(
        "POST",
        &format!("skills/drafts/{id}/revise"),
        json!({"expectedDigest": d1, "trigger": "PR description",
               "instructions": "EDITED: lead with user impact, list tests, flag gaps."}),
        None,
    )
    .await;
    let d2 = revised["draft"]["current"]["digest"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(d1, d2);
    let (st, stale) = http(
        "POST",
        &format!("skills/drafts/{id}/review"),
        json!({"expectedDigest": d1, "verdict": "approve"}),
        None,
    )
    .await;
    assert_eq!((st, stale["error"].as_str()), (409, Some("stale_draft")));
    let (st, _) = http(
        "POST",
        &format!("skills/drafts/{id}/review"),
        json!({"expectedDigest": d2, "verdict": "approve"}),
        t,
    )
    .await;
    assert_eq!(st, 403, "only the owner approves");
    let approved = ok(
        "POST",
        &format!("skills/drafts/{id}/review"),
        json!({"expectedDigest": d2, "verdict": "approve"}),
        None,
    )
    .await;
    let sv = approved["skillVersionId"].as_str().unwrap().to_owned();
    let (st, _) = http(
        "POST",
        &format!("skills/drafts/{id}/review"),
        json!({"expectedDigest": d2, "verdict": "approve"}),
        None,
    )
    .await;
    assert_eq!(st, 409, "approval applies once");

    // After approval: the edited, pinned wording; an unrelated task and another project get none.
    let after = context(&tok, &issue, "Write the PR description").await;
    assert_eq!(after["skills"][0]["skillVersionId"], sv.as_str());
    assert_eq!(after["skills"][0]["digest"], d2.as_str());
    assert!(
        after["skills"][0]["instructions"]
            .as_str()
            .unwrap()
            .starts_with("EDITED")
    );
    let pinned = ok(
        "GET",
        &format!("context/{}", after["id"].as_str().unwrap()),
        Value::Null,
        t,
    )
    .await;
    assert_eq!(pinned["manifest"]["skillVersionIds"], json!([sv]));
    let old = ok(
        "GET",
        &format!("context/{}", before["id"].as_str().unwrap()),
        Value::Null,
        t,
    )
    .await;
    assert_eq!(old["manifest"]["skillVersionIds"], json!([]));
    assert_eq!(
        context(&tok, &issue, "Fix CSS overflow").await["skills"],
        json!([])
    );
    assert_eq!(
        context(&s_tok, &s_issue, "PR description").await["skills"],
        json!([])
    );

    // Repeated feedback covered by the installed skill proposes nothing new.
    let fb3 = owner_feedback(&issue, &writer, "f3").await;
    let covered = ok(
        "POST",
        "skills/drafts",
        propose("pr-description-2", "PR description", &[&fb3, &fb1]),
        t,
    )
    .await;
    assert_eq!(covered["status"], "covered");
    assert_eq!(covered["skill"]["key"], "pr-description");
    assert_eq!(drafts().await.len(), 1);

    // A dismissal suppresses repeats from the same evidence.
    let fb4 = owner_feedback(&issue, &writer, "f4").await;
    let notes = ok(
        "POST",
        "skills/drafts",
        propose("release-notes", "release notes", &[&fb3, &fb4]),
        t,
    )
    .await;
    let nid = notes["draft"]["id"].as_str().unwrap().to_owned();
    ok(
        "POST",
        &format!("skills/drafts/{nid}/review"),
        json!({"expectedDigest": notes["draft"]["current"]["digest"], "verdict": "dismiss"}),
        None,
    )
    .await;
    let repeat = ok(
        "POST",
        "skills/drafts",
        propose("release-notes", "release notes", &[&fb4, &fb3]),
        t,
    )
    .await;
    assert_eq!(repeat["status"], "suppressed");
    assert_eq!(drafts().await.len(), 2);
    Ok(())
}
