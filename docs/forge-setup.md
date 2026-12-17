# Forge Setup Templates and Credential Broker Checklist

This guide documents owner setup templates and verification checklists for [ADR-0018](adr/0018-forge-identity.md) and [F1–F2](specs/delivery.md).

> Real forge operations remain blocked (`external_setup_blocked`) until the owner explicitly configures the forge account, provisions non-secret credential references in the broker, and completes account verification. Black Shores never invents app IDs, hostnames, callback endpoints, or tokens, and never inherits a developer's personal Git config, SSH agent, or CLI login (`~/.config/gh`, `~/.config/glab-cli`).

## Account and Git identity rules

1. **Dedicated automation account (recommended):** Create a dedicated bot/automation account on your GitHub or GitLab instance with explicit Git author and committer name/email values.
2. **Existing personal account (allowed with opt-in intake):** You may explicitly select an existing personal account, but assignment intake and mention intake default to **off** so personal assignments never auto-start agent work.
3. **Separate Git transport credentials:** A forge CLI login (`gh` or `glab`) does **not** establish Git transport identity. Bind a separately scoped `git_ssh` or `git_https` credential reference before authorizing `git_push`.
4. **No secret material in Black Shores:** Store only non-secret references (`ref://agenix/...`, `ref://sops/...`, `ref://broker-cli/...`, `/run/secrets/...`, or `env:...`). Raw token literals and private key blocks are rejected (`409 secret_literal_rejected`).

## GitHub setup templates

### Mode 1: Isolated `gh` CLI (`gh_cli`)

Use a broker-owned isolated `GH_CONFIG_DIR` or fine-grained secret reference scoped strictly to your target host and explicit repositories.

- **Minimum permissions:**
  - `Metadata`: Read-only (verify effective remote account ID and repository identity).
  - `Issues`: Read & write (only if enabling selective intake or deliberate public updates).
  - `Pull requests`: Read & write (open/comment on pull requests under project policy).
  - `Contents`: Read & write via a **separate** `git_ssh` or `git_https` transport binding.
- **Callback verification (optional unless webhook intake is enabled):**
  - Endpoint template: `https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/github`
  - Signature header: `X-Hub-Signature-256` (`HMAC-SHA256`)
  - Delivery ID header: `X-GitHub-Delivery`
  - Secret reference placeholder: `ref://agenix/forge/github-webhook-secret`
- **Secret references (agenix / sops-nix / broker CLI):**
  - Forge CLI credential: `ref://agenix/forge/github-bot-token` (or `ref://broker-cli/gh/bot-profile`)
  - Git transport credential: `ref://agenix/forge/github-bot-ssh-key`
  - Webhook secret (optional): `ref://sops/forge/github-webhook-secret`

```yaml
# Replace all <PLACEHOLDER> values locally. Never commit secrets.
provider: github
mode: gh_cli
allowed_host: <YOUR_FORGE_HOST>
repository: <YOUR_ORG_OR_USER>/<YOUR_REPO>
expected_account_id: <YOUR_GITHUB_NUMERIC_OR_NODE_ACCOUNT_ID>
forge_cli_secret_ref: ref://agenix/forge/github-bot-token
git_transport_secret_ref: ref://agenix/forge/github-bot-ssh-key
webhook_url: https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/github
webhook_signature_header: X-Hub-Signature-256
webhook_secret_ref: ref://agenix/forge/github-webhook-secret
```

### Mode 2: GitHub App + Webhook (`github_app`)

Use a private GitHub App installed only on explicitly selected repositories with signed webhook callbacks.

- **Minimum permissions:**
  - `Repository metadata`: Read-only
  - `Issues`: Read & write
  - `Pull requests`: Read & write
  - `Contents`: Read & write (paired with separate Git transport binding)
  - Webhook events: `issues`, `issue_comment`, `pull_request`
- **Callback verification (required):**
  - Configure Webhook URL: `https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/github`
  - Provision a high-entropy webhook secret via agenix/sops-nix (`ref://agenix/forge/github-app-webhook-secret`).
  - Confirm `X-Hub-Signature-256` (`HMAC-SHA256`) signature verification succeeds on a signed ping event before marking callback verified.
- **Secret references:**
  - App private key PEM: `ref://agenix/forge/github-app-private-key` (mode `0400`, broker user only)
  - Webhook secret: `ref://agenix/forge/github-app-webhook-secret`
  - Separate Git transport reference: `ref://agenix/forge/github-git-transport-ref`

```yaml
# Replace all <PLACEHOLDER> values locally. Never invent or commit IDs/secrets.
provider: github
mode: github_app
allowed_host: <YOUR_FORGE_HOST>
repository: <YOUR_ORG_OR_USER>/<YOUR_REPO>
app_id: <YOUR_GITHUB_APP_ID>
installation_id: <YOUR_GITHUB_INSTALLATION_ID>
expected_account_id: <YOUR_GITHUB_APP_BOT_ACCOUNT_ID>
private_key_secret_ref: ref://agenix/forge/github-app-private-key
webhook_url: https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/github
webhook_signature_header: X-Hub-Signature-256
webhook_secret_ref: ref://agenix/forge/github-app-webhook-secret
```

## GitLab setup templates

### Mode 1: Isolated `glab` CLI (`glab_cli`)

Use a broker-owned isolated `GLAB_CONFIG_DIR` or scoped token reference for your explicit GitLab host and project path.

- **Minimum permissions:**
  - `read_user`: Verify the effective numeric GitLab user ID.
  - `api` (or `read_api` for intake-only): Open/comment on merge requests and read assigned issues on permitted projects.
  - `write_repository`: Via a **separate** `git_ssh` or `git_https` transport binding.
- **Callback verification (optional unless webhook intake is enabled):**
  - Endpoint template: `https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/gitlab`
  - Token header: `X-Gitlab-Token` (constant-time match against `webhook_secret_ref`)
  - Delivery ID header: `X-Gitlab-Event-UUID`
  - Secret reference placeholder: `ref://agenix/forge/gitlab-webhook-token`

```yaml
# Replace all <PLACEHOLDER> values locally. Never commit secrets.
provider: gitlab
mode: glab_cli
allowed_host: <YOUR_FORGE_HOST>
repository: <YOUR_GROUP_OR_USER>/<YOUR_PROJECT>
expected_account_id: <YOUR_GITLAB_NUMERIC_USER_ID>
forge_cli_secret_ref: ref://broker-cli/glab/bot-profile
git_transport_secret_ref: ref://agenix/forge/gitlab-bot-ssh-key
webhook_url: https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/gitlab
webhook_token_header: X-Gitlab-Token
webhook_secret_ref: ref://agenix/forge/gitlab-webhook-token
```

### Mode 2: GitLab Project / Group Access Token + Webhook (`gitlab_token`)

Use a dedicated GitLab Project or Group Access Token (bot account) with an explicit expiry date and verified project webhook.

- **Minimum permissions:**
  - Role: `Developer` (minimum required for merge requests and branches)
  - Scopes: `read_user`, `api` (and `write_repository` on a separate Git transport binding)
  - Webhook triggers: `Issues events`, `Comments`, `Merge request events`
- **Callback verification (required):**
  - Endpoint template: `https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/gitlab`
  - Verify `X-Gitlab-Token` in constant time against `ref://agenix/forge/gitlab-webhook-token` and deduplicate on `X-Gitlab-Event-UUID`.

```yaml
# Replace all <PLACEHOLDER> values locally. Never invent or commit IDs/secrets.
provider: gitlab
mode: gitlab_token
allowed_host: <YOUR_FORGE_HOST>
repository: <YOUR_GROUP_OR_USER>/<YOUR_PROJECT>
expected_account_id: <YOUR_GITLAB_BOT_NUMERIC_USER_ID>
token_secret_ref: ref://agenix/forge/gitlab-project-token
token_expires_at: <YYYY-MM-DDT00:00:00Z>
webhook_url: https://<YOUR_BLACK_SHORES_HOST>/api/webhooks/gitlab
webhook_token_header: X-Gitlab-Token
webhook_secret_ref: ref://agenix/forge/gitlab-webhook-token
```

## Owner verification checklist

1. Create the explicit forge account under **Infrastructure → Credentials** with explicit host, stable `expectedAccountId`, and Git author/committer name and email.
2. Add redacted credential bindings (`forge_cli` and separately `git_ssh` or `git_https`) using only secret references and explicit permitted repositories and capabilities.
3. For webhook modes (`github_app` or `gitlab_token`), provision `webhookSecretRef` and verify the callback signature before enabling intake.
4. Run broker verification on each binding (`POST /api/forge/bindings/{id}/verify`). Any missing, expired, revoked, or unexpected remote account fails closed with **no fallback**.
5. Map the verified account and bindings in **Project → Settings → Repository and forge identity**, leaving assignment intake opt-in until ready.

## Offline conformance testing

In local tests with `BS_AUTH_MODE=local_test_stub`, setting `BS_FORGE_BROKER=fake` enables the in-memory synthetic fake broker (`ref://fake/...` entries only, zero files, zero network calls). Setting `BS_FORGE_BROKER=fake` is refused at startup when `BS_AUTH_MODE=required`. Without `BS_FORGE_BROKER=fake`, all verification and execution calls remain blocked with `409 external_setup_blocked`.
