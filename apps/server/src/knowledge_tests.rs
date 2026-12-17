//! PC-10 vault acceptance (K1–K4) against a disposable database and a synthetic temporary vault.
use super::*;
use crate::tests::{DB_TEST_LOCK, fresh_migrated_db};
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use tower::ServiceExt;

/// A synthetic vault directory, removed afterwards.
struct TempVault(PathBuf);

impl TempVault {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("bs-vault-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        knowledge::set_vault_dir(Some(dir.clone()));
        TempVault(dir)
    }
    fn put(&self, rel: &str, text: &str) {
        let p = self.0.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }
}

impl Drop for TempVault {
    fn drop(&mut self) {
        knowledge::set_vault_dir(None);
        coordinator::uninstall();
        auth::set_mode(auth::Mode::LocalTestStub);
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(crate) async fn http(
    method: &str,
    path: &str,
    body: Value,
    bearer: Option<&str>,
) -> (u16, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(format!("/api/{path}"))
        .header("host", "shores.test")
        .header("content-type", "application/json")
        .header(auth::CSRF_HEADER, auth::CSRF_VALUE);
    if let Some(t) = bearer {
        req = req.header("authorization", format!("Bearer {t}"));
    }
    let body = if body.is_null() {
        Body::empty()
    } else {
        Body::from(body.to_string())
    };
    let res = api::service(get(ready))
        .oneshot(req.body(body).unwrap())
        .await
        .unwrap();
    let status = res.status().as_u16();
    let bytes = to_bytes(res.into_body(), 4 << 20).await.unwrap();
    let parsed = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
    (status, parsed)
}

pub(crate) async fn ok(method: &str, path: &str, body: Value, bearer: Option<&str>) -> Value {
    let (st, v) = http(method, path, body, bearer).await;
    assert_eq!(st, 200, "{method} {path}: {v}");
    v
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

/// Bind a coordinator, create a specialist with a bearer token and assign it to a new issue.
pub(crate) async fn specialist_on(project: &str, name: &str) -> (String, String, String) {
    let (st, ho) = http(
        "POST",
        "coordinator/handover",
        json!({"idempotencyKey": format!("ho-{name}"), "expectedVersion": current_gen().await, "name": "Coord"}),
        None,
    )
    .await;
    assert_eq!(st, 200, "{ho}");
    let coord = ho["token"].as_str().unwrap().to_owned();
    let agent = ok(
        "POST",
        "agents",
        json!({"idempotencyKey": format!("ag-{name}"), "expectedVersion": 0, "name": name, "role": "r"}),
        Some(&coord),
    )
    .await;
    let profile = agent["agent"]["id"].as_str().unwrap().to_owned();
    let actor = agent["agent"]["actorId"].as_str().unwrap().to_owned();
    let mut c = connect().await.unwrap();
    let tx = c.transaction().await.unwrap();
    let tok = auth::issue_service_token(&tx, &actor, None, name)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let pv: i64 = ok("GET", &format!("projects/{project}"), Value::Null, None).await["version"]
        .as_i64()
        .unwrap();
    let created = ok(
        "POST",
        &format!("projects/{project}/issues"),
        json!({"idempotencyKey": format!("iss-{name}"), "expectedVersion": pv, "title": format!("{name} task")}),
        None,
    )
    .await;
    let issue = created["issue"]["id"].as_str().unwrap().to_owned();
    ok(
        "POST",
        &format!("issues/{issue}/assign"),
        json!({
            "idempotencyKey": format!("asg-{name}"),
            "expectedVersion": created["issue"]["version"],
            "profileId": profile,
            "scopeId": created["issue"]["scopeId"],
        }),
        None,
    )
    .await;
    (actor, tok, issue)
}

async fn current_gen() -> i64 {
    let c = connect().await.unwrap();
    c.query_opt("SELECT generation FROM coordinator_binding", &[])
        .await
        .unwrap()
        .map_or(0, |r| r.get::<_, i32>(0) as i64)
}

fn review_note() -> &'static str {
    include_str!("../../../examples/vault/review.md")
}

fn delivery_note() -> &'static str {
    include_str!("../../../examples/vault/delivery.md")
}

fn paths(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|r| r["path"].as_str().unwrap().to_owned())
        .collect()
}

// K1/K2/K3 · Owner edits persist as files; literal alias search returns path, line, heading and
// digest; zero matches and an unavailable vault are distinguishable.
#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc10_k1_owner_write_and_literal_alias_search() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc10_k1", &lock).await?;
    let vault = TempVault::new("k1");

    let saved = ok(
        "POST",
        "knowledge/write",
        json!({"idempotencyKey": "w1", "path": "projects/WEB/review.md",
               "expectedDigest": null, "content": review_note()}),
        None,
    )
    .await;
    assert_eq!(saved["status"], "saved");
    assert_eq!(saved["note"]["path"], "projects/WEB/review.md");
    let d = saved["note"]["digest"].as_str().unwrap().to_owned();
    assert_eq!(
        std::fs::read_to_string(vault.path("projects/WEB/review.md"))?,
        review_note()
    );
    // Replaying the same request updates the note at most once and returns the same link.
    let again = ok(
        "POST",
        "knowledge/write",
        json!({"idempotencyKey": "w1", "path": "projects/WEB/review.md",
               "expectedDigest": null, "content": review_note()}),
        None,
    )
    .await;
    assert_eq!(again, saved);
    ok(
        "POST",
        "knowledge/write",
        json!({"idempotencyKey": "w2", "path": "projects/WEB/delivery.md",
               "expectedDigest": null, "content": delivery_note()}),
        None,
    )
    .await;

    let found = ok(
        "POST",
        "knowledge/search",
        json!({"terms": ["green check"], "projectKey": "WEB"}),
        None,
    )
    .await;
    assert_eq!(found["status"], "matched");
    let r = &found["results"][0];
    assert_eq!(r["path"], "projects/WEB/review.md");
    assert_eq!(r["line"], 9);
    assert_eq!(r["heading"], "What does Accept do?");
    assert_eq!(r["digest"], d.as_str());
    assert!(r["excerpt"].as_str().unwrap().contains("Accept records"));

    // A German alias finds the same file.
    let alias = ok(
        "POST",
        "knowledge/search",
        json!({"terms": ["Freigabe"], "projectKey": "WEB"}),
        None,
    )
    .await;
    assert!(paths(&alias["results"]).contains(&"projects/WEB/review.md".to_owned()));

    // Literal: regex metacharacters are plain text, and zero matches is a clean result.
    let none = ok(
        "POST",
        "knowledge/search",
        json!({"terms": ["green.*check"], "projectKey": "WEB"}),
        None,
    )
    .await;
    assert_eq!(none["status"], "no_match");
    assert_eq!(none["results"], json!([]));

    // History records the owner as author.
    let h = ok(
        "GET",
        "knowledge/history?path=projects%2FWEB%2Freview.md",
        Value::Null,
        None,
    )
    .await;
    assert_eq!(h["revisions"].as_array().unwrap().len(), 1);
    assert_eq!(h["revisions"][0]["origin"], "owner");
    assert_eq!(h["revisions"][0]["actorId"], "owner");

    // Restart: a new connection reads the same persisted state from disk and database.
    let note = ok(
        "GET",
        "knowledge/note?path=projects%2FWEB%2Freview.md",
        Value::Null,
        None,
    )
    .await;
    assert_eq!(note["digest"], d.as_str());
    assert_eq!(note["backlinks"][0]["path"], "projects/WEB/delivery.md");

    // Failure is not zero matches.
    knowledge::set_vault_dir(Some(vault.path("missing")));
    let (st, err) = http(
        "POST",
        "knowledge/search",
        json!({"terms": ["green check"]}),
        None,
    )
    .await;
    assert_eq!(
        (st, err["error"].as_str()),
        (503, Some("vault_unavailable"))
    );
    Ok(())
}

// K1/K3 acceptance · An agent cannot discover a private note through a backlink, a symlink, an
// attachment, a hard link or result counts; path escapes and revoked access are refused.
#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc10_k2_agent_view_resists_leaks() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc10_k2", &lock).await?;
    let vault = TempVault::new("k2");
    vault.put("projects/WEB/review.md", review_note());
    vault.put(
        "shared/glossary.md",
        "# Glossary\n\nKeywords: green check\n",
    );
    vault.put(
        "private/secret.md",
        "# Secret\n\ngreen check private plan. See [review](../projects/WEB/review.md)\n",
    );
    vault.put("projects/SHOP/plan.md", "# Shop\n\ngreen check in shop\n");
    vault.put("projects/WEB/diagram.bin", "attachment");
    vault.put("private/photo.bin", "private attachment");
    std::os::unix::fs::symlink(
        vault.path("private/secret.md"),
        vault.path("projects/WEB/linked.md"),
    )?;
    std::os::unix::fs::symlink(vault.path("private"), vault.path("projects/WEB/privdir"))?;
    std::fs::hard_link(
        vault.path("projects/SHOP/plan.md"),
        vault.path("projects/WEB/hard.md"),
    )?;
    let (_actor, tok, issue) = specialist_on("WEB", "Frontend").await;
    let t = Some(tok.as_str());

    let found = ok(
        "POST",
        "knowledge/search",
        json!({"terms": ["green check"], "issueId": issue}),
        t,
    )
    .await;
    let mut got = paths(&found["results"]);
    got.dedup();
    assert_eq!(got, ["projects/WEB/review.md", "shared/glossary.md"]);
    assert_eq!(found["searchedFiles"], 2);
    assert_eq!(found["matchedFiles"], 2);

    let tree = ok(
        "GET",
        &format!("knowledge/tree?issueId={issue}"),
        Value::Null,
        t,
    )
    .await;
    let listed = paths(&tree["files"]);
    assert_eq!(
        listed,
        [
            "projects/WEB/diagram.bin",
            "projects/WEB/review.md",
            "shared/glossary.md"
        ]
    );

    // The private note links to review.md, but its backlink is filtered out.
    let note = ok(
        "GET",
        &format!("knowledge/note?issueId={issue}&path=projects%2FWEB%2Freview.md"),
        Value::Null,
        t,
    )
    .await;
    assert_eq!(note["backlinks"], json!([]));
    let owner_note = ok(
        "GET",
        "knowledge/note?path=projects%2FWEB%2Freview.md",
        Value::Null,
        None,
    )
    .await;
    assert_eq!(owner_note["backlinks"][0]["path"], "private/secret.md");

    for p in [
        "private/secret.md",
        "projects/WEB/linked.md",
        "projects/WEB/privdir/secret.md",
        "projects/WEB/hard.md",
        "projects/SHOP/plan.md",
    ] {
        let (st, _) = http(
            "GET",
            &format!("knowledge/note?issueId={issue}&path={}", enc(p)),
            Value::Null,
            t,
        )
        .await;
        assert_eq!(st, 404, "{p}");
    }
    let (st, _) = http(
        "GET",
        &format!("knowledge/raw?issueId={issue}&path=private%2Fphoto.bin"),
        Value::Null,
        t,
    )
    .await;
    assert_eq!(st, 404);
    let (st, raw) = http(
        "GET",
        &format!("knowledge/raw?issueId={issue}&path=projects%2FWEB%2Fdiagram.bin"),
        Value::Null,
        t,
    )
    .await;
    assert_eq!((st, raw), (200, json!("attachment")));
    // Even the owner cannot read through a symlink.
    let (st, _) = http(
        "GET",
        "knowledge/note?path=projects%2FWEB%2Flinked.md",
        Value::Null,
        None,
    )
    .await;
    assert_eq!(st, 404);
    for bad in [
        "../etc/passwd",
        "projects/WEB/../../private/secret.md",
        "/abs.md",
        "projects/WEB/.git/x.md",
    ] {
        let (st, v) = http(
            "GET",
            &format!("knowledge/note?issueId={issue}&path={}", enc(bad)),
            Value::Null,
            t,
        )
        .await;
        assert_eq!(
            (st, v["error"].as_str()),
            (400, Some("invalid_path")),
            "{bad}"
        );
    }
    // Writing through a symlinked directory is refused and the private file is untouched.
    let (st, _) = http(
        "POST",
        "knowledge/write",
        json!({"idempotencyKey": "sym", "issueId": issue, "path": "projects/WEB/privdir/secret.md",
               "expectedDigest": null, "content": "overwritten"}),
        t,
    )
    .await;
    assert_eq!(st, 409);
    assert!(std::fs::read_to_string(vault.path("private/secret.md"))?.contains("private plan"));

    // Without project context or with another project the agent sees nothing.
    let (st, _) = http("POST", "knowledge/search", json!({"terms": ["green"]}), t).await;
    assert_eq!(st, 403);
    let (st, _) = http(
        "POST",
        "knowledge/search",
        json!({"terms": ["green"], "projectKey": "SHOP"}),
        t,
    )
    .await;
    assert_eq!(st, 403);

    // Revoking issue access closes the vault view immediately.
    ok(
        "POST",
        &format!("issues/{issue}/access/revoke"),
        json!({"idempotencyKey": "rv", "actorId": _actor}),
        None,
    )
    .await;
    let (st, _) = http(
        "POST",
        "knowledge/search",
        json!({"terms": ["green check"], "issueId": issue}),
        t,
    )
    .await;
    assert_eq!(st, 403);
    Ok(())
}

// K1 · Concurrent edits preserve both contributions; external edits keep history; rollback.
#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc10_k3_digest_conflicts_external_edits_and_restore() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc10_k3", &lock).await?;
    let vault = TempVault::new("k3");
    vault.put("shared/printer.md", "# Printer\n\nNozzle: 0.4 mm\n");
    let note = ok(
        "GET",
        "knowledge/note?path=shared%2Fprinter.md",
        Value::Null,
        None,
    )
    .await;
    let base = note["digest"].as_str().unwrap().to_owned();

    let first = ok(
        "POST",
        "knowledge/write",
        json!({"idempotencyKey": "a", "path": "shared/printer.md", "expectedDigest": base,
               "content": "# Printer\n\nNozzle: 0.4 mm\nBed: 60 C\n"}),
        None,
    )
    .await;
    // A second tab saved against the same base: rejected, both contributions returned.
    let (st, conflict) = http(
        "POST",
        "knowledge/write",
        json!({"idempotencyKey": "b", "path": "shared/printer.md", "expectedDigest": base,
               "content": "# Printer\n\nNozzle: 0.4 mm\nSpeed: 120 mm/s\n"}),
        None,
    )
    .await;
    assert_eq!(st, 409);
    assert_eq!(conflict["error"], "digest_conflict");
    assert_eq!(conflict["currentDigest"], first["note"]["digest"]);
    assert!(
        conflict["currentContent"]
            .as_str()
            .unwrap()
            .contains("Bed: 60 C")
    );
    assert!(
        conflict["proposedContent"]
            .as_str()
            .unwrap()
            .contains("Speed")
    );
    let c = connect().await?;
    let kept: i64 = c
        .query_one("SELECT count(*) FROM vault_conflict", &[])
        .await?
        .get(0);
    assert_eq!(kept, 1);
    // Replaying the conflicting request returns the same conflict without a second record.
    let (st2, again) = http(
        "POST",
        "knowledge/write",
        json!({"idempotencyKey": "b", "path": "shared/printer.md", "expectedDigest": base,
               "content": "# Printer\n\nNozzle: 0.4 mm\nSpeed: 120 mm/s\n"}),
        None,
    )
    .await;
    assert_eq!((st2, &again), (409, &conflict));

    // An ordinary editor changes the file. The next save with the old digest conflicts, and
    // history keeps the external edit with an unknown author.
    vault.put("shared/printer.md", "# Printer\n\nNozzle: 0.6 mm\n");
    let (st, _) = http(
        "POST",
        "knowledge/write",
        json!({"idempotencyKey": "c", "path": "shared/printer.md",
               "expectedDigest": first["note"]["digest"], "content": "# Printer\n"}),
        None,
    )
    .await;
    assert_eq!(st, 409);
    let h = ok(
        "GET",
        "knowledge/history?path=shared%2Fprinter.md",
        Value::Null,
        None,
    )
    .await;
    let origins: Vec<&str> = h["revisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["origin"].as_str().unwrap())
        .collect();
    assert_eq!(origins, ["external", "owner", "external"]);
    assert_eq!(h["revisions"][0]["actorId"], Value::Null);

    // Roll back to the owner's revision; history grows and the file matches the snapshot.
    let owner_rev = h["revisions"][1]["id"].as_str().unwrap();
    let current = h["revisions"][0]["digest"].clone();
    let restored = ok(
        "POST",
        "knowledge/restore",
        json!({"idempotencyKey": "r1", "revisionId": owner_rev, "expectedDigest": current}),
        None,
    )
    .await;
    assert_eq!(restored["note"]["digest"], first["note"]["digest"]);
    assert!(std::fs::read_to_string(vault.path("shared/printer.md"))?.contains("Bed: 60 C"));
    let h = ok(
        "GET",
        "knowledge/history?path=shared%2Fprinter.md",
        Value::Null,
        None,
    )
    .await;
    assert_eq!(h["revisions"][0]["origin"], "restore");
    assert_eq!(h["revisions"][0]["restoredFromId"], owner_rev);
    Ok(())
}

// K3 · A missing fact yields one inbox question across retries; the answer resumes work.
#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc10_k4_clarification_once_and_answer() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc10_k4", &lock).await?;
    let vault = TempVault::new("k4");
    vault.put("projects/WEB/printer.md", "# Printer\n\nNozzle: 0.4 mm\n");
    vault.put("shared/printer.md", "# Printer\n\nNozzle: 0.6 mm\n");
    vault.put("private/note.md", "# Private\n");
    let (_actor, tok, issue) = specialist_on("WEB", "Maker").await;
    let (_o, other_tok, _other_issue) = specialist_on("SHOP", "Shopper").await;
    let t = Some(tok.as_str());

    let miss = ok(
        "POST",
        "knowledge/search",
        json!({"terms": ["bed temperature"], "issueId": issue}),
        t,
    )
    .await;
    assert_eq!(miss["status"], "no_match");
    let ask = json!({
        "issueId": issue, "questionKey": "printer-bed-temperature",
        "question": "What bed temperature should the printer use? Notes disagree on the nozzle.",
        "checkedRefs": [
            {"path": "projects/WEB/printer.md", "line": 3},
            {"path": "shared/printer.md", "line": 3, "digest": "sha256:old"}
        ]
    });
    let first = ok("POST", "clarifications", ask.clone(), t).await;
    assert_eq!(first["created"], true);
    let refs = first["clarification"]["checkedRefs"].as_array().unwrap();
    assert_eq!(refs.len(), 2, "conflicting notes include both sources");
    assert!(refs[0]["excerpt"].as_str().unwrap().contains("0.4 mm"));
    assert_eq!(refs[1]["stale"], true);
    let retry = ok("POST", "clarifications", ask.clone(), t).await;
    assert_eq!(retry["created"], false);
    assert_eq!(retry["clarification"]["id"], first["clarification"]["id"]);
    let id = first["clarification"]["id"].as_str().unwrap().to_owned();

    // Untrusted refs cannot launder private paths into the inbox.
    let (st, _) = http(
        "POST",
        "clarifications",
        json!({"issueId": issue, "questionKey": "x", "question": "q",
               "checkedRefs": [{"path": "private/note.md"}]}),
        t,
    )
    .await;
    assert_eq!(st, 404);
    // Another project's specialist can neither ask on this issue nor see the question.
    let (st, _) = http("POST", "clarifications", ask.clone(), Some(&other_tok)).await;
    assert_eq!(st, 403);
    let theirs = ok("GET", "clarifications", Value::Null, Some(&other_tok)).await;
    assert_eq!(theirs["clarifications"], json!([]));
    let (st, _) = http(
        "GET",
        &format!("clarifications/{id}"),
        Value::Null,
        Some(&other_tok),
    )
    .await;
    assert_eq!(st, 404);

    // The owner sees exactly one open question; only the owner answers.
    let inbox = ok("GET", "clarifications?state=open", Value::Null, None).await;
    assert_eq!(inbox["clarifications"].as_array().unwrap().len(), 1);
    let (st, _) = http(
        "POST",
        &format!("clarifications/{id}/answer"),
        json!({"idempotencyKey": "ans-agent", "expectedVersion": 1, "answer": "60 C"}),
        t,
    )
    .await;
    assert_eq!(st, 403);
    let answered = ok(
        "POST",
        &format!("clarifications/{id}/answer"),
        json!({"idempotencyKey": "ans", "expectedVersion": 1, "answer": "60 C"}),
        None,
    )
    .await;
    assert_eq!(answered["clarification"]["state"], "answered");
    let replay = ok(
        "POST",
        &format!("clarifications/{id}/answer"),
        json!({"idempotencyKey": "ans", "expectedVersion": 1, "answer": "60 C"}),
        None,
    )
    .await;
    assert_eq!(replay, answered);
    let (st, stale) = http(
        "POST",
        &format!("clarifications/{id}/answer"),
        json!({"idempotencyKey": "ans2", "expectedVersion": 1, "answer": "70 C"}),
        None,
    )
    .await;
    assert_eq!((st, stale["error"].as_str()), (409, Some("stale_version")));

    // The asking agent resumes from the answer; a retry of the question returns it, not a new one.
    let mine = ok("GET", &format!("clarifications/{id}"), Value::Null, t).await;
    assert_eq!(mine["clarification"]["answer"], "60 C");
    let after = ok("POST", "clarifications", ask, t).await;
    assert_eq!(
        (
            after["created"].clone(),
            after["clarification"]["state"].clone()
        ),
        (json!(false), json!("answered"))
    );
    let events = ok(
        "GET",
        &format!("events?issueId={issue}&kind=clarification.answered"),
        Value::Null,
        None,
    )
    .await;
    assert_eq!(events["events"].as_array().unwrap().len(), 1);
    let count: i64 = connect()
        .await?
        .query_one("SELECT count(*) FROM clarification", &[])
        .await?
        .get(0);
    assert_eq!(count, 1);
    Ok(())
}

// K4 · Agent maintenance: project notes save with attribution once; protected notes require
// review bound to the exact proposal and base; read-only paths refuse.
#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc10_k5_agent_maintenance_review_and_read_only() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc10_k5", &lock).await?;
    let vault = TempVault::new("k5");
    vault.put("projects/WEB/policies/release.md", "# Release\n");
    let (actor, tok, issue) = specialist_on("WEB", "Keeper").await;
    let t = Some(tok.as_str());

    let body = json!({"idempotencyKey": "m1", "issueId": issue, "path": "projects/WEB/printer.md",
        "expectedDigest": null, "content": "# Printer\n\nBed: 60 C\n", "sourceRef": "issue comment"});
    let saved = ok("POST", "knowledge/write", body.clone(), t).await;
    assert_eq!(saved["status"], "saved");
    assert_eq!(ok("POST", "knowledge/write", body, t).await, saved);
    // A new attempt with the same content is a no-op rather than a second revision.
    let same = ok(
        "POST",
        "knowledge/write",
        json!({"idempotencyKey": "m2", "issueId": issue, "path": "projects/WEB/printer.md",
               "expectedDigest": saved["note"]["digest"], "content": "# Printer\n\nBed: 60 C\n"}),
        t,
    )
    .await;
    assert_eq!(same["status"], "unchanged");
    let h = ok(
        "GET",
        &format!("knowledge/history?issueId={issue}&path=projects%2FWEB%2Fprinter.md"),
        Value::Null,
        t,
    )
    .await;
    assert_eq!(h["revisions"].as_array().unwrap().len(), 1);
    assert_eq!(h["revisions"][0]["actorId"], actor.as_str());
    assert_eq!(h["revisions"][0]["origin"], "agent");
    assert_eq!(h["revisions"][0]["sourceRef"], "issue comment");

    // Owner marks a path read-only; the agent is refused and the file is unchanged.
    ok(
        "POST",
        "knowledge/policies",
        json!({"pathPrefix": "projects/WEB/policies", "mode": "read_only"}),
        None,
    )
    .await;
    let (st, _) = http(
        "POST",
        "knowledge/policies",
        json!({"pathPrefix": "projects", "mode": "write"}),
        t,
    )
    .await;
    assert_eq!(st, 403);
    let rel = ok(
        "GET",
        &format!("knowledge/note?issueId={issue}&path=projects%2FWEB%2Fpolicies%2Frelease.md"),
        Value::Null,
        t,
    )
    .await;
    let (st, ro) = http(
        "POST",
        "knowledge/write",
        json!({"idempotencyKey": "m3", "issueId": issue, "path": "projects/WEB/policies/release.md",
               "expectedDigest": rel["digest"], "content": "# Release\nchanged\n"}),
        t,
    )
    .await;
    assert_eq!((st, ro["error"].as_str()), (403, Some("read_only_path")));

    // Shared notes default to review: a proposal, not a silent edit.
    let (st, p) = http(
        "POST",
        "knowledge/write",
        json!({"idempotencyKey": "m4", "issueId": issue, "path": "shared/printer.md",
               "expectedDigest": null, "content": "# Printer\n\nShared bed: 60 C\n"}),
        t,
    )
    .await;
    assert_eq!((st, p["status"].as_str()), (200, Some("review_required")));
    assert!(!vault.path("shared/printer.md").exists());
    let pid = p["proposal"]["id"].as_str().unwrap().to_owned();
    let (st, _) = http("GET", "knowledge/proposals", Value::Null, t).await;
    assert_eq!(st, 403);
    let (st, stale) = http(
        "POST",
        &format!("knowledge/proposals/{pid}/decide"),
        json!({"verdict": "approve", "expectedDigest": "sha256:other"}),
        None,
    )
    .await;
    assert_eq!((st, stale["error"].as_str()), (409, Some("stale_proposal")));
    let approved = ok(
        "POST",
        &format!("knowledge/proposals/{pid}/decide"),
        json!({"verdict": "approve", "expectedDigest": p["proposal"]["digest"]}),
        None,
    )
    .await;
    assert_eq!(approved["status"], "approved");
    assert!(std::fs::read_to_string(vault.path("shared/printer.md"))?.contains("Shared bed"));
    let (st, _) = http(
        "POST",
        &format!("knowledge/proposals/{pid}/decide"),
        json!({"verdict": "approve", "expectedDigest": p["proposal"]["digest"]}),
        None,
    )
    .await;
    assert_eq!(st, 409);

    // Vault events carry no paths or content (events are readable by any actor).
    let ev = ok("GET", "events?kind=vault.note_saved", Value::Null, None).await;
    assert!(!ev.to_string().contains("printer"));
    Ok(())
}

#[test]
fn pc10_normalize_rejects_escapes() {
    for bad in [
        "",
        "/a.md",
        "a/../b.md",
        "./a.md",
        "a//b.md",
        ".hidden.md",
        "a\\b.md",
        "a/\u{0}.md",
    ] {
        assert!(knowledge::normalize(bad).is_err(), "{bad:?}");
    }
    assert_eq!(
        knowledge::normalize(" shared/a b.md ").unwrap(),
        "shared/a b.md"
    );
    let _ = Path::new("");
}
