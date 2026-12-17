//! PC-11: GitHub and GitLab setup templates and owner checklists.
//!
//! Enumerates the exact permissions, callback/webhook verification, secret
//! references, and owner setup steps for the selected provider and integration
//! mode. Never invents real app IDs, client IDs, hostnames, or tokens, and
//! keeps real setup marked `externalSetupBlocked: true` until verified.
use crate::api::{Result, invalid};
use serde_json::{Value, json};

#[derive(Default)]
pub struct ProjectSetupContext {
    pub project_key: Option<String>,
    pub host: Option<String>,
    pub repository_path: Option<String>,
    pub account_configured: bool,
    pub account_kind: Option<String>,
    pub forge_binding_verified: bool,
    pub git_binding_verified: bool,
    pub webhook_secret_configured: bool,
    pub callback_verified: bool,
}

pub fn validate_provider_mode(provider: &str, mode: &str) -> Result<()> {
    match (provider, mode) {
        ("github", "gh_cli" | "github_app") | ("gitlab", "glab_cli" | "gitlab_token") => Ok(()),
        _ => Err(invalid()),
    }
}

pub fn build_template(provider: &str, mode: &str, ctx: &ProjectSetupContext) -> Result<Value> {
    validate_provider_mode(provider, mode)?;

    let host_placeholder = ctx.host.as_deref().unwrap_or("<YOUR_FORGE_HOST>");
    let repo_placeholder = ctx
        .repository_path
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or("<YOUR_ORG_OR_USER>/<YOUR_REPO>");

    let webhook_required = matches!(mode, "github_app" | "gitlab_token");
    let setup_ready = ctx.account_configured
        && ctx.forge_binding_verified
        && (!webhook_required || (ctx.webhook_secret_configured && ctx.callback_verified));
    let external_setup_blocked = !setup_ready;
    let blocked_reason = if setup_ready {
        ""
    } else if !ctx.account_configured {
        "external_setup_required"
    } else if !ctx.forge_binding_verified {
        "awaiting_verification"
    } else {
        "callback_verification_required"
    };

    let (mode_label, summary, permissions, callback, secret_refs, checklist, rendered) = match (
        provider, mode,
    ) {
        ("github", "gh_cli") => (
            "GitHub · Isolated gh CLI",
            "Broker-owned isolated gh CLI login or fine-grained secret reference for explicit repositories, paired with a separate Git transport binding.",
            json!([
                { "scope": "Metadata", "access": "read", "purpose": "Verify effective GitHub account ID and repository identity." },
                { "scope": "Issues", "access": "read-write", "purpose": "Optional selective intake and deliberate public status updates." },
                { "scope": "Pull requests", "access": "read-write", "purpose": "Open and comment on pull requests when project policy permits." },
                { "scope": "Contents", "access": "read-write (separate Git binding)", "purpose": "Push integrated branches only through a separate Git HTTPS/SSH transport credential." }
            ]),
            json!({
                "required": false,
                "endpointTemplate": "https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/github",
                "signatureHeader": "X-Hub-Signature-256",
                "deliveryIdHeader": "X-GitHub-Delivery",
                "algorithm": "HMAC-SHA256",
                "secretRefPlaceholder": "ref://agenix/forge/github-webhook-secret",
                "steps": [
                    "If enabling webhook intake, configure a repository webhook pointing to https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/github with content type application/json.",
                    "Generate a high-entropy webhook secret locally and provision it via agenix or sops-nix; store only its reference in Black Shores.",
                    "Verify X-Hub-Signature-256 and deduplicate on X-GitHub-Delivery before scheduling intake."
                ]
            }),
            json!([
                {
                    "role": "forge_cli",
                    "kind": "agenix_file",
                    "exampleRef": "ref://agenix/forge/github-bot-token",
                    "provisioningNote": "Runtime file mode 0400 owned by the broker user (or isolated broker GH_CONFIG_DIR profile). Never copy ~/.config/gh into worker checkouts."
                },
                {
                    "role": "git_ssh",
                    "kind": "agenix_file",
                    "exampleRef": "ref://agenix/forge/github-bot-ssh-key",
                    "provisioningNote": "Separately scoped SSH deploy/automation key for Git transport; gh CLI login alone does not establish Git transport identity."
                },
                {
                    "role": "webhook_secret",
                    "kind": "sops_file",
                    "exampleRef": "ref://sops/forge/github-webhook-secret",
                    "provisioningNote": "Optional unless webhook intake is enabled; never store the raw secret in PostgreSQL or tracked files."
                }
            ]),
            json!([
                {
                    "id": "select_account",
                    "title": "Select explicit GitHub account and Git author/committer identity",
                    "detail": "Recommend a dedicated automation account. If using an existing personal account, keep assignment intake OFF until explicitly opted in.",
                    "required": true,
                    "completed": ctx.account_configured
                },
                {
                    "id": "provision_forge_ref",
                    "title": "Provision isolated gh CLI credential reference",
                    "detail": "Create a broker-owned secret reference (agenix/sops-nix or isolated GH_CONFIG_DIR) restricted to the target host and repositories.",
                    "required": true,
                    "completed": ctx.forge_binding_verified
                },
                {
                    "id": "verify_account",
                    "title": "Verify effective remote account ID in broker",
                    "detail": "Run credential verification and confirm the returned stable account ID matches expectedAccountId with zero fallback.",
                    "required": true,
                    "completed": ctx.forge_binding_verified
                },
                {
                    "id": "provision_git_transport",
                    "title": "Bind separate Git SSH or HTTPS transport credential",
                    "detail": "Bind a separately scoped git_ssh or git_https credential before enabling git_push operations.",
                    "required": false,
                    "completed": ctx.git_binding_verified
                }
            ]),
            format!(
                "# Black Shores · GitHub Isolated gh CLI Setup Template\n\
                     # Replace all <PLACEHOLDER> values locally. Never commit secrets.\n\
                     provider: github\n\
                     mode: gh_cli\n\
                     allowed_host: {host_placeholder}\n\
                     repository: {repo_placeholder}\n\
                     expected_account_id: <YOUR_GITHUB_NUMERIC_OR_NODE_ACCOUNT_ID>\n\
                     forge_cli_secret_ref: ref://agenix/forge/github-bot-token\n\
                     git_transport_secret_ref: ref://agenix/forge/github-bot-ssh-key\n\
                     # Optional webhook intake callback:\n\
                     webhook_url: https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/github\n\
                     webhook_signature_header: X-Hub-Signature-256\n\
                     webhook_secret_ref: ref://agenix/forge/github-webhook-secret\n\
                     # Isolated broker CLI check (run only in broker-owned config dir):\n\
                     # GH_CONFIG_DIR=<BROKER_ISOLATED_DIR> GH_HOST={host_placeholder} gh api user --jq .id"
            ),
        ),
        ("github", "github_app") => (
            "GitHub · GitHub App Installation",
            "Dedicated GitHub App installation scoped to explicit repositories with signed webhook callbacks and short-lived installation tokens.",
            json!([
                { "scope": "Repository metadata", "access": "read", "purpose": "Resolve stable repository ID and installation account." },
                { "scope": "Issues", "access": "read-write", "purpose": "Selective assignment intake and explicit public updates." },
                { "scope": "Pull requests", "access": "read-write", "purpose": "Open pull requests and post reviewed updates." },
                { "scope": "Contents", "access": "read-write", "purpose": "Push branches only when paired with a verified Git transport binding and project approval." },
                { "scope": "Webhook events", "access": "issues, issue_comment, pull_request", "purpose": "Receive signed delivery events without polling personal credentials." }
            ]),
            json!({
                "required": true,
                "endpointTemplate": "https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/github",
                "signatureHeader": "X-Hub-Signature-256",
                "deliveryIdHeader": "X-GitHub-Delivery",
                "algorithm": "HMAC-SHA256",
                "secretRefPlaceholder": "ref://agenix/forge/github-app-webhook-secret",
                "steps": [
                    "Register a private GitHub App on your forge host with Webhook URL https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/github.",
                    "Set a high-entropy Webhook secret and provision it via agenix or sops-nix as webhookSecretRef.",
                    "Subscribe only to issues, issue_comment, and pull_request events; install the app only on explicitly selected repositories.",
                    "Confirm webhook signature verification (X-Hub-Signature-256) succeeds before enabling assignment intake."
                ]
            }),
            json!([
                {
                    "role": "forge_cli",
                    "kind": "agenix_file",
                    "exampleRef": "ref://agenix/forge/github-app-private-key",
                    "provisioningNote": "GitHub App private key PEM stored in broker-only runtime secret path (mode 0400). Store App ID and Installation ID in local broker config, never invent IDs."
                },
                {
                    "role": "webhook_secret",
                    "kind": "agenix_file",
                    "exampleRef": "ref://agenix/forge/github-app-webhook-secret",
                    "provisioningNote": "Shared HMAC-SHA256 secret for X-Hub-Signature-256 callback verification."
                },
                {
                    "role": "git_https",
                    "kind": "agenix_file",
                    "exampleRef": "ref://agenix/forge/github-git-transport-ref",
                    "provisioningNote": "Separate Git HTTPS/SSH transport credential reference for branch pushes."
                }
            ]),
            json!([
                {
                    "id": "register_app",
                    "title": "Register GitHub App on owner forge host (external owner step)",
                    "detail": "Create the app with minimum permissions and install it only on explicitly permitted repositories. Do not commit App ID or private key.",
                    "required": true,
                    "completed": ctx.account_configured
                },
                {
                    "id": "provision_app_refs",
                    "title": "Provision private key and webhook secret references",
                    "detail": "Configure agenix/sops-nix secret references for the app key and webhook secret; store only references in Black Shores.",
                    "required": true,
                    "completed": ctx.webhook_secret_configured
                },
                {
                    "id": "verify_callback",
                    "title": "Verify webhook callback signature (X-Hub-Signature-256)",
                    "detail": "Deliver a signed ping event to https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/github and confirm HMAC-SHA256 verification passes.",
                    "required": true,
                    "completed": ctx.callback_verified
                },
                {
                    "id": "verify_account",
                    "title": "Verify installation account identity in broker",
                    "detail": "Verify the binding and confirm expectedAccountId matches the installed app bot account.",
                    "required": true,
                    "completed": ctx.forge_binding_verified
                }
            ]),
            format!(
                "# Black Shores · GitHub App Setup Template\n\
                     # Replace all <PLACEHOLDER> values locally. Never invent or commit IDs/secrets.\n\
                     provider: github\n\
                     mode: github_app\n\
                     allowed_host: {host_placeholder}\n\
                     repository: {repo_placeholder}\n\
                     app_id: <YOUR_GITHUB_APP_ID>\n\
                     installation_id: <YOUR_GITHUB_INSTALLATION_ID>\n\
                     expected_account_id: <YOUR_GITHUB_APP_BOT_ACCOUNT_ID>\n\
                     private_key_secret_ref: ref://agenix/forge/github-app-private-key\n\
                     webhook_url: https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/github\n\
                     webhook_signature_header: X-Hub-Signature-256\n\
                     webhook_secret_ref: ref://agenix/forge/github-app-webhook-secret\n\
                     permissions:\n\
                       metadata: read\n\
                       issues: write\n\
                       pull_requests: write\n\
                       contents: write"
            ),
        ),
        ("gitlab", "glab_cli") => (
            "GitLab · Isolated glab CLI",
            "Broker-owned isolated glab CLI profile or scoped token reference for explicit GitLab host and project path, paired with a separate Git transport binding.",
            json!([
                { "scope": "read_user", "access": "read", "purpose": "Verify effective GitLab account ID on the configured host." },
                { "scope": "api (or read_api for intake-only)", "access": "scoped to selected project", "purpose": "Create/comment on merge requests and read assigned issues when enabled." },
                { "scope": "write_repository (separate Git binding)", "access": "separate Git transport credential", "purpose": "Push branches only through a separately scoped git_https or git_ssh binding." }
            ]),
            json!({
                "required": false,
                "endpointTemplate": "https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/gitlab",
                "signatureHeader": "X-Gitlab-Token",
                "deliveryIdHeader": "X-Gitlab-Event-UUID",
                "algorithm": "Constant-time token comparison",
                "secretRefPlaceholder": "ref://agenix/forge/gitlab-webhook-token",
                "steps": [
                    "If enabling webhook intake, add a GitLab Project Webhook to https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/gitlab.",
                    "Provision a high-entropy Secret Token via agenix or sops-nix and record only webhookSecretRef in Black Shores.",
                    "Verify X-Gitlab-Token in constant time and deduplicate on X-Gitlab-Event-UUID."
                ]
            }),
            json!([
                {
                    "role": "forge_cli",
                    "kind": "broker_cli_profile",
                    "exampleRef": "ref://broker-cli/glab/bot-profile",
                    "provisioningNote": "Isolated GLAB_CONFIG_DIR owned by the broker process; never read or copy ~/.config/glab-cli."
                },
                {
                    "role": "git_ssh",
                    "kind": "agenix_file",
                    "exampleRef": "ref://agenix/forge/gitlab-bot-ssh-key",
                    "provisioningNote": "Separate Git SSH deploy/bot key for git_push; glab login alone does not grant Git transport identity."
                },
                {
                    "role": "webhook_secret",
                    "kind": "sops_file",
                    "exampleRef": "ref://sops/forge/gitlab-webhook-token",
                    "provisioningNote": "Optional unless webhook intake is enabled."
                }
            ]),
            json!([
                {
                    "id": "select_account",
                    "title": "Select explicit GitLab account and Git author/committer identity",
                    "detail": "Recommend a dedicated automation/bot account. Keep assignment intake opt-in for personal accounts.",
                    "required": true,
                    "completed": ctx.account_configured
                },
                {
                    "id": "provision_forge_ref",
                    "title": "Provision isolated glab CLI profile or token reference",
                    "detail": "Configure a broker-owned GLAB_CONFIG_DIR or agenix/sops-nix secret reference scoped to the target host and project.",
                    "required": true,
                    "completed": ctx.forge_binding_verified
                },
                {
                    "id": "verify_account",
                    "title": "Verify effective remote GitLab account ID in broker",
                    "detail": "Run binding verification and confirm the returned stable account ID matches expectedAccountId without fallback.",
                    "required": true,
                    "completed": ctx.forge_binding_verified
                },
                {
                    "id": "provision_git_transport",
                    "title": "Bind separate Git SSH or HTTPS transport credential",
                    "detail": "Add a separately scoped git_ssh or git_https binding before enabling Git pushes.",
                    "required": false,
                    "completed": ctx.git_binding_verified
                }
            ]),
            format!(
                "# Black Shores · GitLab Isolated glab CLI Setup Template\n\
                     # Replace all <PLACEHOLDER> values locally. Never commit secrets.\n\
                     provider: gitlab\n\
                     mode: glab_cli\n\
                     allowed_host: {host_placeholder}\n\
                     repository: {repo_placeholder}\n\
                     expected_account_id: <YOUR_GITLAB_NUMERIC_USER_ID>\n\
                     forge_cli_secret_ref: ref://broker-cli/glab/bot-profile\n\
                     git_transport_secret_ref: ref://agenix/forge/gitlab-bot-ssh-key\n\
                     # Optional webhook intake callback:\n\
                     webhook_url: https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/gitlab\n\
                     webhook_token_header: X-Gitlab-Token\n\
                     webhook_secret_ref: ref://agenix/forge/gitlab-webhook-token\n\
                     # Isolated broker CLI check (run only in broker-owned config dir):\n\
                     # GLAB_CONFIG_DIR=<BROKER_ISOLATED_DIR> GITLAB_HOST={host_placeholder} glab api user"
            ),
        ),
        ("gitlab", "gitlab_token") => (
            "GitLab · Project / Group Access Token + Webhook",
            "Dedicated GitLab Project or Group Access Token (bot user) with explicit expiry, minimum role/scopes, and verified webhook callback.",
            json!([
                { "scope": "read_user", "access": "read", "purpose": "Verify the bot user's stable numeric GitLab ID." },
                { "scope": "api", "access": "Developer role (minimum needed)", "purpose": "Open merge requests and post explicit updates on permitted projects." },
                { "scope": "write_repository", "access": "separate Git transport binding", "purpose": "Push branches only through an explicit git_https or git_ssh transport credential." },
                { "scope": "Webhook triggers", "access": "Issues events, Comments, Merge request events", "purpose": "Deliver selective intake events verified with X-Gitlab-Token." }
            ]),
            json!({
                "required": true,
                "endpointTemplate": "https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/gitlab",
                "signatureHeader": "X-Gitlab-Token",
                "deliveryIdHeader": "X-Gitlab-Event-UUID",
                "algorithm": "Constant-time token comparison",
                "secretRefPlaceholder": "ref://agenix/forge/gitlab-webhook-token",
                "steps": [
                    "Create a Project Webhook at https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/gitlab enabling Issues, Comments, and Merge Request events.",
                    "Set a high-entropy Secret Token and provision it via agenix or sops-nix as webhookSecretRef.",
                    "Confirm X-Gitlab-Token verification passes before enabling selective intake."
                ]
            }),
            json!([
                {
                    "role": "forge_cli",
                    "kind": "agenix_file",
                    "exampleRef": "ref://agenix/forge/gitlab-project-token",
                    "provisioningNote": "GitLab Project/Group Access Token stored in broker-only secret path (mode 0400) with explicit expiry date."
                },
                {
                    "role": "webhook_secret",
                    "kind": "agenix_file",
                    "exampleRef": "ref://agenix/forge/gitlab-webhook-token",
                    "provisioningNote": "Shared secret verified against X-Gitlab-Token header."
                },
                {
                    "role": "git_https",
                    "kind": "agenix_file",
                    "exampleRef": "ref://agenix/forge/gitlab-git-transport-token",
                    "provisioningNote": "Separately scoped Git transport credential reference for branch pushes."
                }
            ]),
            json!([
                {
                    "id": "create_project_token",
                    "title": "Create GitLab Project/Group Access Token with expiry (external owner step)",
                    "detail": "Create a dedicated bot token with minimum role and explicit expiration date; never paste the token into Black Shores.",
                    "required": true,
                    "completed": ctx.account_configured
                },
                {
                    "id": "provision_refs",
                    "title": "Provision token and webhook secret references",
                    "detail": "Store token and webhook secret via agenix/sops-nix and enter only their non-secret references.",
                    "required": true,
                    "completed": ctx.webhook_secret_configured
                },
                {
                    "id": "verify_callback",
                    "title": "Verify webhook callback token (X-Gitlab-Token)",
                    "detail": "Send a test webhook event to https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/gitlab and confirm X-Gitlab-Token verification passes.",
                    "required": true,
                    "completed": ctx.callback_verified
                },
                {
                    "id": "verify_account",
                    "title": "Verify bot account ID in broker",
                    "detail": "Run binding verification and confirm the returned GitLab user ID matches expectedAccountId.",
                    "required": true,
                    "completed": ctx.forge_binding_verified
                }
            ]),
            format!(
                "# Black Shores · GitLab Project/Group Token Setup Template\n\
                     # Replace all <PLACEHOLDER> values locally. Never invent or commit IDs/secrets.\n\
                     provider: gitlab\n\
                     mode: gitlab_token\n\
                     allowed_host: {host_placeholder}\n\
                     repository: {repo_placeholder}\n\
                     expected_account_id: <YOUR_GITLAB_BOT_NUMERIC_USER_ID>\n\
                     token_secret_ref: ref://agenix/forge/gitlab-project-token\n\
                     token_expires_at: <YYYY-MM-DDT00:00:00Z>\n\
                     webhook_url: https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/gitlab\n\
                     webhook_token_header: X-Gitlab-Token\n\
                     webhook_secret_ref: ref://agenix/forge/gitlab-webhook-token\n\
                     scopes: [read_user, api]"
            ),
        ),
        _ => return Err(invalid()),
    };

    Ok(json!({
        "provider": provider,
        "mode": mode,
        "modeLabel": mode_label,
        "summary": summary,
        "projectKey": ctx.project_key,
        "externalSetupBlocked": external_setup_blocked,
        "blockedReason": blocked_reason,
        "accountRecommendation": if ctx.account_kind.as_deref() == Some("existing_personal") {
            "Existing personal account selected: keep assignment intake opt-in (OFF by default) so personal assignments never start agent work unexpectedly."
        } else {
            "Dedicated automation account is recommended. Existing personal accounts are allowed with explicit selection and opt-in intake."
        },
        "gitTransportNote": "A forge CLI login does not establish Git transport identity. Configure a separately scoped git_https or git_ssh credential binding for Git push operations.",
        "requiredPermissions": permissions,
        "callbackVerification": callback,
        "secretReferences": secret_refs,
        "ownerChecklist": checklist,
        "renderedTemplate": rendered,
    }))
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn all_supported_modes_enumerate_required_fields_and_block_by_default() {
        for (provider, mode, header) in [
            ("github", "gh_cli", "X-Hub-Signature-256"),
            ("github", "github_app", "X-Hub-Signature-256"),
            ("gitlab", "glab_cli", "X-Gitlab-Token"),
            ("gitlab", "gitlab_token", "X-Gitlab-Token"),
        ] {
            let tpl = build_template(provider, mode, &ProjectSetupContext::default()).unwrap();
            assert_eq!(tpl["provider"], provider);
            assert_eq!(tpl["mode"], mode);
            assert_eq!(tpl["externalSetupBlocked"], true);
            assert_eq!(tpl["callbackVerification"]["signatureHeader"], header);
            assert!(!tpl["requiredPermissions"].as_array().unwrap().is_empty());
            assert!(!tpl["secretReferences"].as_array().unwrap().is_empty());
            assert!(!tpl["ownerChecklist"].as_array().unwrap().is_empty());
            let rendered = tpl["renderedTemplate"].as_str().unwrap();
            assert!(rendered.contains("<YOUR_FORGE_HOST>"));
            assert!(rendered.contains("<YOUR_BLACK_SHORES_HOST>"));
            assert!(!rendered.contains("ghp_"));
            assert!(!rendered.contains("glpat-"));
        }
        assert!(validate_provider_mode("github", "glab_cli").is_err());
        assert!(validate_provider_mode("gitlab", "github_app").is_err());
    }
}
