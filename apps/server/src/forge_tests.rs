//! PC-11: Dedicated backend conformance tests for forge identity, redacted
//! credential bindings, verified/revoked lifecycle, isolated typed broker
//! (Git/gh/glab), setup templates/checklists, and secret redaction.
use super::*;
use crate::tests::{DB_TEST_LOCK, fresh_migrated_db};
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use tower::ServiceExt;

struct ForgeTestGuard;

impl Drop for ForgeTestGuard {
    fn drop(&mut self) {
        forge_broker::reset();
        coordinator::uninstall();
        auth::set_mode(auth::Mode::LocalTestStub);
        set_fixtures(true);
    }
}

async fn send_http(method: &str, path: &str, body: Value, bearer: Option<&str>) -> (u16, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(format!("/api/{path}"))
        .header("host", "shores.test")
        .header("content-type", "application/json")
        .header(auth::CSRF_HEADER, auth::CSRF_VALUE);
    if let Some(tok) = bearer {
        req = req.header("authorization", format!("Bearer {tok}"));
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
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    let parsed = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()));
    (status, parsed)
}

async fn handover_and_mint_specialist(coord_key: &str, agent_key: &str) -> (String, String) {
    let (st, ho) = send_http(
        "POST",
        "coordinator/handover",
        json!({
            "idempotencyKey": coord_key,
            "expectedVersion": 0,
            "name": "Forge Coord"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "handover failed: {ho}");
    let coord_tok = ho["token"].as_str().unwrap().to_owned();

    let (st, ag) = send_http(
        "POST",
        "agents",
        json!({
            "idempotencyKey": agent_key,
            "expectedVersion": 0,
            "name": "Forge Specialist",
            "role": "Implementer"
        }),
        Some(&coord_tok),
    )
    .await;
    assert_eq!(st, 200, "create agent failed: {ag}");
    let actor_id = ag["agent"]["actorId"].as_str().unwrap().to_owned();

    let mut c = connect().await.unwrap();
    let tx = c.transaction().await.unwrap();
    let spec_tok = auth::issue_service_token(&tx, &actor_id, None, "forge-spec")
        .await
        .unwrap();
    tx.commit().await.unwrap();
    (coord_tok, spec_tok)
}

/// PC-11 Assertion 1: Explicit forge account, Git author/committer identity,
/// opt-in intake defaults (especially for personal accounts), persistence,
/// replay idempotency, stale version conflict, and owner-only permissions.
#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc11_01_forge_account_identity_project_settings_replay_and_permissions() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc11_01", &lock).await?;
    let _guard = ForgeTestGuard;

    let (_coord_tok, spec_tok) = handover_and_mint_specialist("pc11-ho-1", "pc11-ag-1").await;

    // Project forge settings start unconfigured with intake OFF and setup blocked.
    let (st, initial) = send_http("GET", "projects/WEB/forge-settings", Value::Null, None).await;
    assert_eq!(st, 200, "initial forge settings failed: {initial}");
    assert_eq!(initial["settings"]["configured"], false);
    assert_eq!(initial["settings"]["assignmentIntakeEnabled"], false);
    assert_eq!(initial["settings"]["mentionIntakeEnabled"], false);
    assert_eq!(initial["settings"]["setupBlocked"], true);

    // Non-owner specialist cannot create or view forge accounts/bindings/settings.
    let (st, denied) = send_http("GET", "forge/accounts", Value::Null, Some(&spec_tok)).await;
    assert_eq!(st, 403, "specialist should be forbidden: {denied}");

    // Owner creates an explicit existing personal account (ADR-0018 / F1).
    let create_acct_body = json!({
        "idempotencyKey": "acct-personal-1",
        "expectedVersion": 0,
        "provider": "github",
        "host": "github.example.test",
        "accountKind": "existing_personal",
        "expectedAccountId": "acct-owner-personal-42",
        "accountLogin": "owner-handle",
        "gitAuthorName": "Owner Automation",
        "gitAuthorEmail": "owner-bot@example.test",
        "gitCommitterName": "Black Shores Committer",
        "gitCommitterEmail": "committer@example.test"
    });
    let (st, created) = send_http("POST", "forge/accounts", create_acct_body.clone(), None).await;
    assert_eq!(st, 200, "create account failed: {created}");
    let account_id = created["account"]["id"].as_str().unwrap().to_owned();
    assert_eq!(created["account"]["host"], "github.example.test");
    assert_eq!(created["account"]["accountKind"], "existing_personal");
    assert_eq!(created["account"]["gitAuthorName"], "Owner Automation");
    assert_eq!(
        created["account"]["gitCommitterEmail"],
        "committer@example.test"
    );
    assert_eq!(created["account"]["version"], 1);

    // Exact replay returns the same receipt without duplicating.
    let (st, replay) = send_http("POST", "forge/accounts", create_acct_body, None).await;
    assert_eq!(st, 200, "account replay failed: {replay}");
    assert_eq!(replay["account"]["id"], account_id);

    // Same idempotency key with different payload returns 409 idempotency_conflict.
    let (st, conflict) = send_http(
        "POST",
        "forge/accounts",
        json!({
            "idempotencyKey": "acct-personal-1",
            "expectedVersion": 0,
            "provider": "github",
            "host": "github.example.test",
            "accountKind": "dedicated_automation",
            "expectedAccountId": "acct-other-99",
            "accountLogin": "other",
            "gitAuthorName": "Other",
            "gitAuthorEmail": "other@example.test",
            "gitCommitterName": "Other",
            "gitCommitterEmail": "other@example.test"
        }),
        None,
    )
    .await;
    assert_eq!(st, 409);
    assert_eq!(conflict["error"], "idempotency_conflict");

    // Configure project WEB with the personal account and assignment intake OFF by default.
    let (st, saved) = send_http(
        "POST",
        "projects/WEB/forge-settings",
        json!({
            "idempotencyKey": "pfs-1",
            "expectedVersion": 0,
            "accountId": account_id,
            "repositoryPath": "acme/atlas",
            "setupMode": "gh_cli",
            "assignmentIntakeEnabled": false,
            "mentionIntakeEnabled": false
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "save forge settings failed: {saved}");
    assert_eq!(saved["settings"]["configured"], true);
    assert_eq!(saved["settings"]["assignmentIntakeEnabled"], false);
    assert_eq!(
        saved["settings"]["account"]["gitAuthorEmail"],
        "owner-bot@example.test"
    );
    assert_eq!(saved["settings"]["setupBlocked"], true);
    assert_eq!(saved["settings"]["version"], 1);

    // Stale expectedVersion on update returns 409 stale_version.
    let (st, stale) = send_http(
        "POST",
        "projects/WEB/forge-settings",
        json!({
            "idempotencyKey": "pfs-stale",
            "expectedVersion": 0,
            "accountId": account_id,
            "repositoryPath": "acme/atlas",
            "setupMode": "gh_cli",
            "assignmentIntakeEnabled": true,
            "mentionIntakeEnabled": false
        }),
        None,
    )
    .await;
    assert_eq!(st, 409);
    assert_eq!(stale["error"], "stale_version");
    assert_eq!(stale["currentVersion"], 1);

    // Persisted read-back matches saved state.
    let (st, readback) = send_http("GET", "projects/WEB/forge-settings", Value::Null, None).await;
    assert_eq!(st, 200);
    assert_eq!(readback["settings"]["repositoryPath"], "acme/atlas");
    assert_eq!(readback["settings"]["assignmentIntakeEnabled"], false);
    assert_eq!(
        readback["settings"]["account"]["expectedAccountId"],
        "acct-owner-personal-42"
    );

    Ok(())
}

/// PC-11 Assertion 2: Redacted binding metadata, secret-literal rejection,
/// real-setup-blocked default, and verified/rotated/revoked lifecycle.
#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc11_02_redacted_bindings_secret_rejection_and_lifecycle() -> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc11_02", &lock).await?;
    let _guard = ForgeTestGuard;

    let (st, acct) = send_http(
        "POST",
        "forge/accounts",
        json!({
            "idempotencyKey": "acct-bot-1",
            "expectedVersion": 0,
            "provider": "github",
            "host": "github.example.test",
            "accountKind": "dedicated_automation",
            "expectedAccountId": "acct-gh-bot-1",
            "accountLogin": "black-shores-bot",
            "gitAuthorName": "Black Shores Bot",
            "gitAuthorEmail": "bot@example.test",
            "gitCommitterName": "Black Shores Bot",
            "gitCommitterEmail": "bot@example.test"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "create account failed: {acct}");
    let account_id = acct["account"]["id"].as_str().unwrap().to_owned();

    // Raw token literals MUST be rejected and never stored.
    for raw_secret in [
        "ghp_1234567890abcdefghijklmnopqrstuvwxyz",
        "github_pat_11AAAAAA_secretvalue",
        "glpat-abcdef1234567890",
        "-----BEGIN OPENSSH PRIVATE KEY-----",
    ] {
        let (st, err) = send_http(
            "POST",
            "forge/bindings",
            json!({
                "idempotencyKey": format!("bad-secret-{}", raw_secret.len()),
                "expectedVersion": 0,
                "accountId": account_id,
                "label": "Leaked token attempt",
                "bindingRole": "forge_cli",
                "integrationMode": "gh_cli",
                "allowedHost": "github.example.test",
                "secretRefKind": "agenix_file",
                "secretRef": raw_secret,
                "permittedRepositories": ["acme/atlas"],
                "capabilities": ["create_pr"]
            }),
            None,
        )
        .await;
        assert_eq!(st, 409, "raw secret should be rejected: {err}");
        assert_eq!(err["error"], "secret_literal_rejected");
    }

    // Create valid redacted binding using secret reference only.
    let (st, created) = send_http(
        "POST",
        "forge/bindings",
        json!({
            "idempotencyKey": "bind-gh-1",
            "expectedVersion": 0,
            "accountId": account_id,
            "label": "GitHub bot CLI",
            "bindingRole": "forge_cli",
            "integrationMode": "gh_cli",
            "allowedHost": "github.example.test",
            "secretRefKind": "fake_test_ref",
            "secretRef": "ref://fake/github-bot",
            "permittedRepositories": ["acme/atlas"],
            "capabilities": ["read_issue", "create_pr", "comment_pr"]
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "create binding failed: {created}");
    let binding_id = created["binding"]["id"].as_str().unwrap().to_owned();
    assert_eq!(created["binding"]["status"], "unverified");
    assert_eq!(created["binding"]["setupBlocked"], true);
    assert_eq!(created["binding"]["secretRef"], "ref://fake/github-bot");
    assert!(created["binding"].get("secretValue").is_none());

    // By default (live broker blocked), verify MUST stay external_setup_blocked.
    let (st, blocked) = send_http(
        "POST",
        &format!("forge/bindings/{binding_id}/verify"),
        json!({
            "idempotencyKey": "verify-blocked-1",
            "expectedVersion": 1
        }),
        None,
    )
    .await;
    assert_eq!(st, 409, "default live broker must stay blocked: {blocked}");
    assert_eq!(blocked["error"], "external_setup_blocked");

    Ok(())
}

/// PC-11 Assertion 3: Setup templates for GitHub and GitLab enumerate actual
/// selected integration mode, required permissions, webhook/callback verification,
/// secret references, zero invented IDs/hosts, and remain external-setup-blocked.
#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc11_03_setup_templates_enumerate_modes_permissions_callbacks_and_block_until_verified()
-> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc11_03", &lock).await?;
    let _guard = ForgeTestGuard;

    for (provider, mode, expected_sig_header) in [
        ("github", "gh_cli", "X-Hub-Signature-256"),
        ("github", "github_app", "X-Hub-Signature-256"),
        ("gitlab", "glab_cli", "X-Gitlab-Token"),
        ("gitlab", "gitlab_token", "X-Gitlab-Token"),
    ] {
        let (st, tpl) = send_http(
            "GET",
            &format!("forge/setup-template?provider={provider}&mode={mode}&projectKey=WEB"),
            Value::Null,
            None,
        )
        .await;
        assert_eq!(st, 200, "template failed for {provider}/{mode}: {tpl}");
        let body = &tpl["template"];
        assert_eq!(body["provider"], provider);
        assert_eq!(body["mode"], mode);
        assert_eq!(body["externalSetupBlocked"], true);
        assert!(
            !body["requiredPermissions"].as_array().unwrap().is_empty(),
            "permissions must be enumerated"
        );
        assert_eq!(
            body["callbackVerification"]["signatureHeader"],
            expected_sig_header
        );
        assert!(
            !body["secretReferences"].as_array().unwrap().is_empty(),
            "secret references must be enumerated"
        );
        assert!(
            !body["ownerChecklist"].as_array().unwrap().is_empty(),
            "owner checklist must be enumerated"
        );
        let rendered = body["renderedTemplate"].as_str().unwrap();
        assert!(
            rendered.contains("<YOUR_FORGE_HOST>") || rendered.contains("<YOUR_BLACK_SHORES_HOST>"),
            "template must use explicit placeholders, not invented hosts"
        );
        assert!(!rendered.contains("ghp_"));
        assert!(!rendered.contains("glpat-"));
    }

    // Mismatched provider/mode combination is rejected with 400 invalid_input.
    let (st, bad) = send_http(
        "GET",
        "forge/setup-template?provider=github&mode=glab_cli",
        Value::Null,
        None,
    )
    .await;
    assert_eq!(st, 400, "mismatched mode should fail: {bad}");

    Ok(())
}

/// PC-11 Assertion 4: Verified/rotated/revoked lifecycle, isolated Git/gh/glab
/// invocation env scrubbing, separate Git transport credential enforcement,
/// project authority/decision checks, and complete secret redaction across API & DB.
#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc11_04_verified_rotated_revoked_lifecycle_and_isolated_gh_glab_git_broker() -> Result<()>
{
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc11_04", &lock).await?;
    let _guard = ForgeTestGuard;

    let fake = std::sync::Arc::new(forge_broker::FakeForgeBroker::with_default_fixtures());
    forge_broker::install(
        std::sync::Arc::clone(&fake) as std::sync::Arc<dyn forge_broker::ForgeBrokerAdapter>
    );

    let (_coord_tok, spec_tok) = handover_and_mint_specialist("pc11-ho-4", "pc11-ag-4").await;

    // 1. Create GitHub & GitLab dedicated automation accounts with explicit Git identities.
    let (st, gh_acct) = send_http(
        "POST",
        "forge/accounts",
        json!({
            "idempotencyKey": "gh-acct-4",
            "expectedVersion": 0,
            "provider": "github",
            "host": "github.example.test",
            "accountKind": "dedicated_automation",
            "expectedAccountId": "acct-gh-bot-1",
            "accountLogin": "black-shores-bot",
            "gitAuthorName": "Black Shores GH Author",
            "gitAuthorEmail": "gh-author@example.test",
            "gitCommitterName": "Black Shores GH Committer",
            "gitCommitterEmail": "gh-committer@example.test"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{gh_acct}");
    let gh_acct_id = gh_acct["account"]["id"].as_str().unwrap().to_owned();

    let (st, gl_acct) = send_http(
        "POST",
        "forge/accounts",
        json!({
            "idempotencyKey": "gl-acct-4",
            "expectedVersion": 0,
            "provider": "gitlab",
            "host": "gitlab.example.test",
            "accountKind": "dedicated_automation",
            "expectedAccountId": "acct-gl-bot-1",
            "accountLogin": "black-shores-gl-bot",
            "gitAuthorName": "Black Shores GL Author",
            "gitAuthorEmail": "gl-author@example.test",
            "gitCommitterName": "Black Shores GL Committer",
            "gitCommitterEmail": "gl-committer@example.test"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{gl_acct}");
    let gl_acct_id = gl_acct["account"]["id"].as_str().unwrap().to_owned();

    // 2. Create separate GitHub forge_cli, GitHub git_ssh, and GitLab forge_cli bindings.
    let (st, gh_cli) = send_http(
        "POST",
        "forge/bindings",
        json!({
            "idempotencyKey": "bind-gh-cli-4",
            "expectedVersion": 0,
            "accountId": gh_acct_id,
            "label": "GitHub Bot CLI",
            "bindingRole": "forge_cli",
            "integrationMode": "gh_cli",
            "allowedHost": "github.example.test",
            "secretRefKind": "fake_test_ref",
            "secretRef": "ref://fake/github-bot",
            "permittedRepositories": ["acme/atlas"],
            "capabilities": ["read_issue", "create_pr", "comment_pr", "push"]
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{gh_cli}");
    let gh_cli_id = gh_cli["binding"]["id"].as_str().unwrap().to_owned();

    let (st, gh_git) = send_http(
        "POST",
        "forge/bindings",
        json!({
            "idempotencyKey": "bind-gh-git-4",
            "expectedVersion": 0,
            "accountId": gh_acct_id,
            "label": "GitHub Bot SSH Transport",
            "bindingRole": "git_ssh",
            "integrationMode": "git_ssh",
            "allowedHost": "github.example.test",
            "secretRefKind": "fake_test_ref",
            "secretRef": "ref://fake/github-bot-git",
            "permittedRepositories": ["acme/atlas"],
            "capabilities": ["push"]
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{gh_git}");
    let gh_git_id = gh_git["binding"]["id"].as_str().unwrap().to_owned();

    let (st, gl_cli) = send_http(
        "POST",
        "forge/bindings",
        json!({
            "idempotencyKey": "bind-gl-cli-4",
            "expectedVersion": 0,
            "accountId": gl_acct_id,
            "label": "GitLab Bot CLI",
            "bindingRole": "forge_cli",
            "integrationMode": "glab_cli",
            "allowedHost": "gitlab.example.test",
            "secretRefKind": "fake_test_ref",
            "secretRef": "ref://fake/gitlab-bot",
            "permittedRepositories": ["acme/atlas-gl"],
            "capabilities": ["read_issue", "create_pr", "comment_pr"]
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{gl_cli}");
    let gl_cli_id = gl_cli["binding"]["id"].as_str().unwrap().to_owned();

    // Verify all three bindings.
    for (bid, key) in [
        (&gh_cli_id, "ver-gh-cli-4"),
        (&gh_git_id, "ver-gh-git-4"),
        (&gl_cli_id, "ver-gl-cli-4"),
    ] {
        let (st, v) = send_http(
            "POST",
            &format!("forge/bindings/{bid}/verify"),
            json!({ "idempotencyKey": key, "expectedVersion": 1 }),
            None,
        )
        .await;
        assert_eq!(st, 200, "verify {bid} failed: {v}");
        assert_eq!(v["binding"]["status"], "verified");
        assert_eq!(v["binding"]["setupBlocked"], false);
    }

    // Configure project WEB with verified GitHub account + bindings; setupBlocked becomes false.
    let (st, pfs) = send_http(
        "POST",
        "projects/WEB/forge-settings",
        json!({
            "idempotencyKey": "pfs-4",
            "expectedVersion": 0,
            "accountId": gh_acct_id,
            "forgeBindingId": gh_cli_id,
            "gitBindingId": gh_git_id,
            "repositoryPath": "acme/atlas",
            "setupMode": "gh_cli",
            "assignmentIntakeEnabled": false,
            "mentionIntakeEnabled": false
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{pfs}");
    assert_eq!(pfs["settings"]["setupBlocked"], false);

    // Project WEB default policy is "ask" for create_pr and push: broker execution without decision fails closed.
    let (st, no_dec) = send_http(
        "POST",
        "forge/broker/execute",
        json!({
            "idempotencyKey": "exec-no-dec",
            "projectKey": "WEB",
            "bindingId": gh_cli_id,
            "operation": "open_pr",
            "targetHost": "github.example.test",
            "targetRepo": "acme/atlas",
            "targetDigest": "sha256:commit-1",
            "title": "Improve dashboard",
            "headBranch": "feat/dashboard",
            "baseBranch": "main"
        }),
        Some(&spec_tok),
    )
    .await;
    assert_eq!(
        st, 409,
        "must require approved decision when policy is ask: {no_dec}"
    );
    assert_eq!(no_dec["error"], "decision_not_approved");

    // Request and approve exact-target create_pr and push decisions.
    let (st, pr_req) = send_http(
        "POST",
        "actions/request",
        json!({
            "idempotencyKey": "req-pr-4",
            "projectKey": "WEB",
            "action": "create_pr",
            "targetDigest": "sha256:commit-1",
            "targetSummary": "Open PR for commit-1"
        }),
        Some(&spec_tok),
    )
    .await;
    assert_eq!(st, 200, "{pr_req}");
    let pr_dec_id = pr_req["decision"]["id"].as_str().unwrap().to_owned();
    let (st, _) = send_http(
        "POST",
        &format!("decisions/{pr_dec_id}/resolve"),
        json!({
            "idempotencyKey": "res-pr-4",
            "expectedVersion": 1,
            "choice": "approve",
            "targetDigest": "sha256:commit-1",
            "surface": "web"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200);

    let (st, push_req) = send_http(
        "POST",
        "actions/request",
        json!({
            "idempotencyKey": "req-push-4",
            "projectKey": "WEB",
            "action": "push",
            "targetDigest": "sha256:commit-1",
            "targetSummary": "Push commit-1"
        }),
        Some(&spec_tok),
    )
    .await;
    assert_eq!(st, 200, "{push_req}");
    let push_dec_id = push_req["decision"]["id"].as_str().unwrap().to_owned();
    let (st, _) = send_http(
        "POST",
        &format!("decisions/{push_dec_id}/resolve"),
        json!({
            "idempotencyKey": "res-push-4",
            "expectedVersion": 1,
            "choice": "approve",
            "targetDigest": "sha256:commit-1",
            "surface": "web"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200);

    // F2: A forge CLI binding alone MUST NOT be accepted for git_push!
    let (st, wrong_role) = send_http(
        "POST",
        "forge/broker/execute",
        json!({
            "idempotencyKey": "exec-wrong-role",
            "projectKey": "WEB",
            "decisionId": push_dec_id,
            "bindingId": gh_cli_id,
            "operation": "git_push",
            "targetHost": "github.example.test",
            "targetRepo": "acme/atlas",
            "targetDigest": "sha256:commit-1",
            "refName": "refs/heads/feat/dashboard"
        }),
        Some(&spec_tok),
    )
    .await;
    assert_eq!(
        st, 409,
        "forge_cli cannot establish Git transport identity: {wrong_role}"
    );
    assert_eq!(wrong_role["error"], "transport_binding_required");

    // Execute open_pr via GitHub gh_cli, git_push via git_ssh, and open_pr via GitLab glab_cli!
    let (st, pr_exec) = send_http(
        "POST",
        "forge/broker/execute",
        json!({
            "idempotencyKey": "exec-gh-pr-4",
            "projectKey": "WEB",
            "decisionId": pr_dec_id,
            "bindingId": gh_cli_id,
            "operation": "open_pr",
            "targetHost": "github.example.test",
            "targetRepo": "acme/atlas",
            "targetDigest": "sha256:commit-1",
            "title": "Improve dashboard",
            "headBranch": "feat/dashboard",
            "baseBranch": "main"
        }),
        Some(&spec_tok),
    )
    .await;
    assert_eq!(st, 200, "gh open_pr failed: {pr_exec}");
    assert_eq!(pr_exec["execution"]["effectiveAccountId"], "acct-gh-bot-1");
    assert_eq!(pr_exec["execution"]["bindingVersion"], 2);

    let (st, push_exec) = send_http(
        "POST",
        "forge/broker/execute",
        json!({
            "idempotencyKey": "exec-gh-push-4",
            "projectKey": "WEB",
            "decisionId": push_dec_id,
            "bindingId": gh_git_id,
            "operation": "git_push",
            "targetHost": "github.example.test",
            "targetRepo": "acme/atlas",
            "targetDigest": "sha256:commit-1",
            "refName": "refs/heads/feat/dashboard",
            "contributorAliases": ["backend-implementer"]
        }),
        Some(&spec_tok),
    )
    .await;
    assert_eq!(st, 200, "git_push failed: {push_exec}");

    let (st, gl_exec) = send_http(
        "POST",
        "forge/broker/execute",
        json!({
            "idempotencyKey": "exec-gl-pr-4",
            "projectKey": "WEB",
            "decisionId": pr_dec_id,
            "bindingId": gl_cli_id,
            "operation": "open_pr",
            "targetHost": "gitlab.example.test",
            "targetRepo": "acme/atlas-gl",
            "targetDigest": "sha256:commit-1",
            "title": "Mirror MR",
            "headBranch": "feat/dashboard",
            "baseBranch": "main"
        }),
        Some(&spec_tok),
    )
    .await;
    assert_eq!(st, 200, "glab open_pr failed: {gl_exec}");

    // Inspect recorded isolated invocations: ambient vars scrubbed, gh/glab/git isolated, explicit Git identity set.
    let invocations = fake.invocations();
    let gh_pr_inv = invocations
        .iter()
        .find(|i| i.binding_id == gh_cli_id && i.action == "open_pr")
        .unwrap();
    assert_eq!(gh_pr_inv.target_repo, "acme/atlas");
    assert_eq!(gh_pr_inv.spec.binary, "gh");
    assert!(
        gh_pr_inv
            .spec
            .args
            .iter()
            .any(|a| a == "github.example.test/acme/atlas")
    );
    assert!(
        gh_pr_inv
            .spec
            .cleared_ambient_vars
            .contains(&"GH_TOKEN".to_owned())
    );
    assert!(
        gh_pr_inv
            .spec
            .cleared_ambient_vars
            .contains(&"SSH_AUTH_SOCK".to_owned())
    );
    assert!(
        gh_pr_inv
            .spec
            .isolated_env
            .get("GH_CONFIG_DIR")
            .unwrap()
            .contains(&gh_cli_id)
    );
    assert_eq!(
        gh_pr_inv
            .spec
            .isolated_env
            .get("GIT_AUTHOR_EMAIL")
            .map(String::as_str),
        Some("gh-author@example.test")
    );

    let git_push_inv = invocations
        .iter()
        .find(|i| i.binding_id == gh_git_id && i.action == "git_push")
        .unwrap();
    assert_eq!(git_push_inv.target_repo, "acme/atlas");
    assert_eq!(git_push_inv.spec.binary, "git");
    assert_eq!(
        git_push_inv
            .spec
            .isolated_env
            .get("GIT_CONFIG_GLOBAL")
            .map(String::as_str),
        Some("/dev/null")
    );
    assert_eq!(
        git_push_inv
            .spec
            .isolated_env
            .get("GIT_COMMITTER_EMAIL")
            .map(String::as_str),
        Some("gh-committer@example.test")
    );

    let gl_pr_inv = invocations
        .iter()
        .find(|i| i.binding_id == gl_cli_id && i.action == "open_pr")
        .unwrap();
    assert_eq!(gl_pr_inv.target_repo, "acme/atlas-gl");
    assert_eq!(gl_pr_inv.spec.binary, "glab");
    assert!(
        gl_pr_inv
            .spec
            .args
            .iter()
            .any(|a| a == "gitlab.example.test/acme/atlas-gl")
    );
    assert!(
        gl_pr_inv
            .spec
            .cleared_ambient_vars
            .contains(&"GITLAB_TOKEN".to_owned())
    );
    assert!(
        gl_pr_inv
            .spec
            .isolated_env
            .get("GLAB_CONFIG_DIR")
            .unwrap()
            .contains(&gl_cli_id)
    );
    assert_eq!(
        gl_pr_inv
            .spec
            .isolated_env
            .get("GIT_AUTHOR_EMAIL")
            .map(String::as_str),
        Some("gl-author@example.test")
    );

    // Rotate gh_cli binding -> status resets to unverified and blocks execution until re-verified.
    let (st, rot) = send_http(
        "POST",
        &format!("forge/bindings/{gh_cli_id}/rotate"),
        json!({
            "idempotencyKey": "rot-gh-4",
            "expectedVersion": 2,
            "secretRef": "ref://fake/github-bot-rotated"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{rot}");
    assert_eq!(rot["binding"]["status"], "unverified");
    assert_eq!(rot["binding"]["rotationCount"], 1);
    assert_eq!(rot["binding"]["version"], 3);

    let (st, blocked_rot) = send_http(
        "POST",
        "forge/broker/execute",
        json!({
            "idempotencyKey": "exec-after-rot",
            "projectKey": "WEB",
            "decisionId": pr_dec_id,
            "bindingId": gh_cli_id,
            "operation": "open_pr",
            "targetHost": "github.example.test",
            "targetRepo": "acme/atlas",
            "targetDigest": "sha256:commit-1",
            "title": "Blocked after rotate",
            "headBranch": "feat/dashboard",
            "baseBranch": "main"
        }),
        Some(&spec_tok),
    )
    .await;
    assert_eq!(st, 409, "{blocked_rot}");
    assert_eq!(blocked_rot["error"], "binding_unverified");

    // Re-verify after rotation -> version 4, verified again.
    let (st, rever) = send_http(
        "POST",
        &format!("forge/bindings/{gh_cli_id}/verify"),
        json!({ "idempotencyKey": "rever-gh-4", "expectedVersion": 3 }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{rever}");
    assert_eq!(rever["binding"]["status"], "verified");
    assert_eq!(rever["binding"]["version"], 4);

    // Revoke gh_cli binding -> immediately blocks execution with zero fallback.
    let (st, rev) = send_http(
        "POST",
        &format!("forge/bindings/{gh_cli_id}/revoke"),
        json!({
            "idempotencyKey": "rev-gh-4",
            "expectedVersion": 4,
            "reason": "Owner rotated off bot token"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200, "{rev}");
    assert_eq!(rev["binding"]["status"], "revoked");
    assert_eq!(rev["binding"]["setupBlocked"], true);

    let (st, after_rev) = send_http(
        "POST",
        "forge/broker/execute",
        json!({
            "idempotencyKey": "exec-after-rev",
            "projectKey": "WEB",
            "decisionId": pr_dec_id,
            "bindingId": gh_cli_id,
            "operation": "open_pr",
            "targetHost": "github.example.test",
            "targetRepo": "acme/atlas",
            "targetDigest": "sha256:commit-1",
            "title": "Blocked after revoke",
            "headBranch": "feat/dashboard",
            "baseBranch": "main"
        }),
        Some(&spec_tok),
    )
    .await;
    assert_eq!(st, 409, "{after_rev}");
    assert_eq!(after_rev["error"], "binding_revoked");

    // Verify ZERO synthetic secrets ever leaked to API responses or DB tables!
    let (st, bindings_list) = send_http("GET", "forge/bindings", Value::Null, None).await;
    assert_eq!(st, 200);
    let (st, audit_list) = send_http("GET", "forge/broker/audit", Value::Null, None).await;
    assert_eq!(st, 200);
    let (st, events_list) = send_http("GET", "events", Value::Null, None).await;
    assert_eq!(st, 200);

    let combined_api =
        format!("{pr_exec}{push_exec}{gl_exec}{bindings_list}{audit_list}{events_list}");
    assert!(
        !combined_api.contains("SYNTHETIC_SECRET_"),
        "Secret material leaked into API response!"
    );

    let db = connect().await?;
    let leak_count: i64 = db
        .query_one(
            "SELECT
                (SELECT count(*) FROM credential_binding WHERE secret_ref LIKE '%SYNTHETIC_SECRET_%' OR last_error LIKE '%SYNTHETIC_SECRET_%')
                + (SELECT count(*) FROM broker_audit_log WHERE reason LIKE '%SYNTHETIC_SECRET_%' OR sanitized_receipt::text LIKE '%SYNTHETIC_SECRET_%')
                + (SELECT count(*) FROM workspace_event WHERE payload::text LIKE '%SYNTHETIC_SECRET_%')
                + (SELECT count(*) FROM command_receipt WHERE result::text LIKE '%SYNTHETIC_SECRET_%')",
            &[],
        )
        .await?
        .get(0);
    assert_eq!(leak_count, 0, "Secret material leaked into PostgreSQL!");

    Ok(())
}

/// PC-11 Assertion 5: No fallback on missing, unexpected account, expired,
/// unpermitted repo/host/capability, arbitrary shell rejection, and uncertain
/// outcome reconciliation without duplicate external writes.
#[tokio::test]
#[ignore = "run via tools/test-db with a fresh disposable PostgreSQL cluster"]
async fn pc11_05_no_fallback_on_missing_unexpected_expired_and_uncertain_reconciliation()
-> Result<()> {
    let lock = DB_TEST_LOCK.lock().await;
    let _db = fresh_migrated_db("test_pc11_05", &lock).await?;
    let _guard = ForgeTestGuard;

    let fake = std::sync::Arc::new(forge_broker::FakeForgeBroker::with_default_fixtures());
    forge_broker::install(
        std::sync::Arc::clone(&fake) as std::sync::Arc<dyn forge_broker::ForgeBrokerAdapter>
    );

    // Allow create_pr in WEB policy so tests isolate binding & broker guards cleanly.
    let (st, proj) = send_http("GET", "projects/WEB", Value::Null, None).await;
    assert_eq!(st, 200);
    let (st, _) = send_http(
        "POST",
        "projects/WEB/policy",
        json!({
            "idempotencyKey": "pol-allow-pr-5",
            "expectedVersion": proj["version"],
            "rules": { "create_pr": "allow" }
        }),
        None,
    )
    .await;
    assert_eq!(st, 200);

    // Create account + one valid verified binding (to prove NO fallback to it!).
    let (st, acct) = send_http(
        "POST",
        "forge/accounts",
        json!({
            "idempotencyKey": "acct-5",
            "expectedVersion": 0,
            "provider": "github",
            "host": "github.example.test",
            "accountKind": "dedicated_automation",
            "expectedAccountId": "acct-gh-bot-1",
            "accountLogin": "black-shores-bot",
            "gitAuthorName": "Bot",
            "gitAuthorEmail": "bot@example.test",
            "gitCommitterName": "Bot",
            "gitCommitterEmail": "bot@example.test"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200);
    let acct_id = acct["account"]["id"].as_str().unwrap().to_owned();

    let (st, good_bind) = send_http(
        "POST",
        "forge/bindings",
        json!({
            "idempotencyKey": "bind-good-5",
            "expectedVersion": 0,
            "accountId": acct_id,
            "label": "Good Verified Binding",
            "bindingRole": "forge_cli",
            "integrationMode": "gh_cli",
            "allowedHost": "github.example.test",
            "secretRefKind": "fake_test_ref",
            "secretRef": "ref://fake/github-bot",
            "permittedRepositories": ["acme/atlas"],
            "capabilities": ["create_pr"]
        }),
        None,
    )
    .await;
    assert_eq!(st, 200);
    let good_id = good_bind["binding"]["id"].as_str().unwrap().to_owned();
    let (st, _) = send_http(
        "POST",
        &format!("forge/bindings/{good_id}/verify"),
        json!({ "idempotencyKey": "ver-good-5", "expectedVersion": 1 }),
        None,
    )
    .await;
    assert_eq!(st, 200);

    // 1. Missing binding -> 409 binding_missing (never falls back to good_id).
    let (st, miss) = send_http(
        "POST",
        "forge/broker/execute",
        json!({
            "idempotencyKey": "exec-missing-5",
            "projectKey": "WEB",
            "bindingId": "nonexistent-binding-id",
            "operation": "open_pr",
            "targetHost": "github.example.test",
            "targetRepo": "acme/atlas",
            "targetDigest": "sha256:d1",
            "title": "Should fail",
            "headBranch": "feat/a",
            "baseBranch": "main"
        }),
        None,
    )
    .await;
    assert_eq!(st, 409, "{miss}");
    assert_eq!(miss["error"], "binding_missing");
    assert_eq!(fake.upstream_count(), 0);

    // 2. Unexpected remote account during verification -> 409 account_mismatch, zero fallback.
    let (st, mm_bind) = send_http(
        "POST",
        "forge/bindings",
        json!({
            "idempotencyKey": "bind-mm-5",
            "expectedVersion": 0,
            "accountId": acct_id,
            "label": "Mismatched CLI login",
            "bindingRole": "forge_cli",
            "integrationMode": "gh_cli",
            "allowedHost": "github.example.test",
            "secretRefKind": "fake_test_ref",
            "secretRef": "ref://fake/mismatch",
            "permittedRepositories": ["acme/atlas"],
            "capabilities": ["create_pr"]
        }),
        None,
    )
    .await;
    assert_eq!(st, 200);
    let mm_id = mm_bind["binding"]["id"].as_str().unwrap().to_owned();
    let (st, mm_res) = send_http(
        "POST",
        &format!("forge/bindings/{mm_id}/verify"),
        json!({ "idempotencyKey": "ver-mm-5", "expectedVersion": 1 }),
        None,
    )
    .await;
    assert_eq!(st, 409, "{mm_res}");
    assert_eq!(mm_res["error"], "account_mismatch");
    assert_eq!(mm_res["actualAccountId"], "acct-unexpected-personal-999");

    // 3. Expired binding (past expiresAt) -> 409 binding_expired, zero fallback.
    let (st, exp_bind) = send_http(
        "POST",
        "forge/bindings",
        json!({
            "idempotencyKey": "bind-exp-5",
            "expectedVersion": 0,
            "accountId": acct_id,
            "label": "Expired Binding",
            "bindingRole": "forge_cli",
            "integrationMode": "gh_cli",
            "allowedHost": "github.example.test",
            "secretRefKind": "fake_test_ref",
            "secretRef": "ref://fake/github-bot",
            "permittedRepositories": ["acme/atlas"],
            "capabilities": ["create_pr"],
            "expiresAt": "2020-01-01T00:00:00Z"
        }),
        None,
    )
    .await;
    assert_eq!(st, 200);
    let exp_id = exp_bind["binding"]["id"].as_str().unwrap().to_owned();
    let (st, exp_res) = send_http(
        "POST",
        &format!("forge/bindings/{exp_id}/verify"),
        json!({ "idempotencyKey": "ver-exp-5", "expectedVersion": 1 }),
        None,
    )
    .await;
    assert_eq!(st, 409, "{exp_res}");
    assert_eq!(exp_res["error"], "binding_expired");

    // 4. Unpermitted repo, wrong host, missing capability, arbitrary shell op all blocked.
    let (st, bad_repo) = send_http(
        "POST",
        "forge/broker/execute",
        json!({
            "idempotencyKey": "exec-bad-repo-5",
            "projectKey": "WEB",
            "bindingId": good_id,
            "operation": "open_pr",
            "targetHost": "github.example.test",
            "targetRepo": "acme/unpermitted",
            "targetDigest": "sha256:d1",
            "title": "Blocked repo",
            "headBranch": "feat/a",
            "baseBranch": "main"
        }),
        None,
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(bad_repo["error"], "repository_not_permitted");

    let (st, bad_host) = send_http(
        "POST",
        "forge/broker/execute",
        json!({
            "idempotencyKey": "exec-bad-host-5",
            "projectKey": "WEB",
            "bindingId": good_id,
            "operation": "open_pr",
            "targetHost": "evil.example.test",
            "targetRepo": "acme/atlas",
            "targetDigest": "sha256:d1",
            "title": "Blocked host",
            "headBranch": "feat/a",
            "baseBranch": "main"
        }),
        None,
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(bad_host["error"], "host_not_allowed");

    let (st, bad_cap) = send_http(
        "POST",
        "forge/broker/execute",
        json!({
            "idempotencyKey": "exec-bad-cap-5",
            "projectKey": "WEB",
            "bindingId": good_id,
            "operation": "comment_pr",
            "targetHost": "github.example.test",
            "targetRepo": "acme/atlas",
            "targetDigest": "sha256:d1",
            "prNumber": 7,
            "commentBody": "No comment_pr capability"
        }),
        None,
    )
    .await;
    assert_eq!(st, 403);
    assert_eq!(bad_cap["error"], "capability_denied");

    let (st, bad_shell) = send_http(
        "POST",
        "forge/broker/execute",
        json!({
            "idempotencyKey": "exec-shell-5",
            "projectKey": "WEB",
            "bindingId": good_id,
            "operation": "shell",
            "targetHost": "github.example.test",
            "targetRepo": "acme/atlas",
            "targetDigest": "sha256:d1"
        }),
        None,
    )
    .await;
    assert_eq!(st, 400);
    assert_eq!(bad_shell["error"], "invalid_input");

    // 5. Uncertain provider outcome reconciles on retry without duplicating the upstream write!
    let (st, unc_bind) = send_http(
        "POST",
        "forge/bindings",
        json!({
            "idempotencyKey": "bind-unc-5",
            "expectedVersion": 0,
            "accountId": acct_id,
            "label": "Uncertain Timeout Binding",
            "bindingRole": "forge_cli",
            "integrationMode": "gh_cli",
            "allowedHost": "github.example.test",
            "secretRefKind": "fake_test_ref",
            "secretRef": "ref://fake/uncertain",
            "permittedRepositories": ["acme/atlas"],
            "capabilities": ["create_pr"]
        }),
        None,
    )
    .await;
    assert_eq!(st, 200);
    let unc_id = unc_bind["binding"]["id"].as_str().unwrap().to_owned();
    let (st, _) = send_http(
        "POST",
        &format!("forge/bindings/{unc_id}/verify"),
        json!({ "idempotencyKey": "ver-unc-5", "expectedVersion": 1 }),
        None,
    )
    .await;
    assert_eq!(st, 200);

    let unc_body = json!({
        "idempotencyKey": "exec-unc-5",
        "projectKey": "WEB",
        "bindingId": unc_id,
        "operation": "open_pr",
        "targetHost": "github.example.test",
        "targetRepo": "acme/atlas",
        "targetDigest": "sha256:uncertain-commit",
        "title": "Reconcile me",
        "headBranch": "feat/reconcile",
        "baseBranch": "main"
    });
    let (st, first) = send_http("POST", "forge/broker/execute", unc_body.clone(), None).await;
    assert_eq!(st, 502, "{first}");
    assert_eq!(first["error"], "provider_outcome_uncertain");
    assert_eq!(first["reconcileRequired"], true);
    assert_eq!(fake.upstream_count(), 1);

    // Retry reconciles the existing upstream result without creating a second upstream write.
    let (st, retry) = send_http("POST", "forge/broker/execute", unc_body, None).await;
    assert_eq!(st, 200, "{retry}");
    assert_eq!(retry["execution"]["reconciled"], true);
    assert_eq!(fake.upstream_count(), 1);

    // 6. Runtime account drift after verification -> blocks without fallback!
    fake.register(
        "ref://fake/github-bot",
        forge_broker::FakeCredentialEntry {
            host: "github.example.test".to_owned(),
            effective_account_id: "acct-drifted-personal-777".to_owned(),
            effective_login: "drifted-personal".to_owned(),
            secret: forge_broker::SecretMaterial::new("SYNTHETIC_SECRET_DRIFT_NEVER_EXPOSE"),
            expired: false,
            simulate_uncertain_once: false,
        },
    );
    let (st, drift) = send_http(
        "POST",
        "forge/broker/execute",
        json!({
            "idempotencyKey": "exec-drift-5",
            "projectKey": "WEB",
            "bindingId": good_id,
            "operation": "open_pr",
            "targetHost": "github.example.test",
            "targetRepo": "acme/atlas",
            "targetDigest": "sha256:drift-commit",
            "title": "Blocked on drift",
            "headBranch": "feat/drift",
            "baseBranch": "main"
        }),
        None,
    )
    .await;
    assert_eq!(st, 409, "{drift}");
    assert_eq!(drift["error"], "account_mismatch");
    assert_eq!(drift["actualAccountId"], "acct-drifted-personal-777");

    Ok(())
}
