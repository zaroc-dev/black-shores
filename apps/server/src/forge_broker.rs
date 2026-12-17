//! PC-11: Trusted credential broker with isolated Git/gh/glab identity,
//! strict ambient environment scrubbing, secret redaction, and offline
//! synthetic fake conformance.
//!
//! Real live forge execution stays blocked (`external_setup_blocked`) until
//! external setup is completed and verified. No personal CLI logins, credential
//! files, or network writes are accessed here.
use crate::api::{Error, Result, invalid};
use axum::http::StatusCode;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    fmt,
    sync::{Arc, Mutex, RwLock},
};

/// Ambient environment variables that MUST be cleared before any broker CLI/Git
/// invocation so personal CLI logins, SSH agents, or global Git config can
/// never be inherited.
pub const AMBIENT_SCRUB_KEYS: &[&str] = &[
    "GH_TOKEN",
    "GITHUB_TOKEN",
    "GH_ENTERPRISE_TOKEN",
    "GH_CONFIG_DIR",
    "GH_HOST",
    "GITLAB_TOKEN",
    "GLAB_TOKEN",
    "GITLAB_HOST",
    "GLAB_CONFIG_DIR",
    "GIT_ASKPASS",
    "GIT_SSH_COMMAND",
    "SSH_AUTH_SOCK",
    "SSH_AGENT_PID",
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_SYSTEM",
    "GIT_CONFIG_NOSYSTEM",
    "GIT_AUTHOR_NAME",
    "GIT_AUTHOR_EMAIL",
    "GIT_COMMITTER_NAME",
    "GIT_COMMITTER_EMAIL",
    "HOME",
    "XDG_CONFIG_HOME",
];

/// Opaque in-memory secret material. Never implements `Serialize`, and its
/// `Debug`/`Display` always render `[REDACTED]`.
#[derive(Clone)]
pub struct SecretMaterial(String);

impl SecretMaterial {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl fmt::Display for SecretMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// Reject raw secret literals so tokens/private keys can never be stored as
/// `secretRef` or `webhookSecretRef`.
pub fn validate_secret_ref(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 500 {
        return Err(invalid());
    }
    if trimmed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(Error(
            StatusCode::CONFLICT,
            json!({ "error": "secret_literal_rejected" }),
        ));
    }
    let lower = trimmed.to_ascii_lowercase();
    let looks_like_secret = trimmed.starts_with("ghp_")
        || trimmed.starts_with("gho_")
        || trimmed.starts_with("ghu_")
        || trimmed.starts_with("ghs_")
        || trimmed.starts_with("github_pat_")
        || trimmed.starts_with("glpat-")
        || trimmed.starts_with("glrt-")
        || trimmed.starts_with("sk-")
        || trimmed.contains("-----begin")
        || lower.starts_with("bearer ")
        || lower.starts_with("ssh-rsa")
        || lower.starts_with("ssh-ed25519")
        || lower.starts_with("ecdsa-sha2");
    if looks_like_secret {
        return Err(Error(
            StatusCode::CONFLICT,
            json!({ "error": "secret_literal_rejected" }),
        ));
    }
    let allowed_prefix = trimmed.starts_with("ref://")
        || trimmed.starts_with("/run/secrets/")
        || trimmed.starts_with("agenix:")
        || trimmed.starts_with("sops:")
        || trimmed.starts_with("env:");
    if !allowed_prefix {
        return Err(invalid());
    }
    Ok(trimmed.to_owned())
}

/// Redact any resolved secret values and known token patterns before writing
/// logs, audit entries, events, or API responses.
pub fn redact_secrets(input: &str, secrets: &[&str]) -> String {
    let mut out = input.to_owned();
    for secret in secrets {
        if !secret.is_empty() {
            out = out.replace(secret, "[REDACTED]");
        }
    }
    for prefix in [
        "ghp_",
        "gho_",
        "ghu_",
        "ghs_",
        "github_pat_",
        "glpat-",
        "glrt-",
        "SYNTHETIC_SECRET_",
    ] {
        while let Some(idx) = out.find(prefix) {
            let end = out[idx..]
                .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | '}' | ']'))
                .map_or(out.len(), |offset| idx + offset);
            out.replace_range(idx..end, "[REDACTED]");
        }
    }
    out
}

#[derive(Clone, Debug)]
pub struct GitIdentity {
    pub author_name: String,
    pub author_email: String,
    pub committer_name: String,
    pub committer_email: String,
}

#[derive(Clone, Debug)]
pub struct BindingContext {
    pub binding_id: String,
    pub binding_version: i32,
    pub provider: String,
    pub binding_role: String,
    pub integration_mode: String,
    pub allowed_host: String,
    pub expected_account_id: String,
    pub secret_ref_kind: String,
    pub secret_ref: String,
    pub git_identity: GitIdentity,
}

/// Typed broker operations only — agents never receive an arbitrary authenticated shell.
#[derive(Clone, Debug)]
pub enum BrokerOperation {
    VerifyAccount,
    OpenPullRequest {
        title: String,
        head_branch: String,
        base_branch: String,
        target_digest: String,
    },
    GitPush {
        ref_name: String,
        target_digest: String,
        contributor_aliases: Vec<String>,
    },
    CommentPullRequest {
        pr_number: u64,
        body: String,
        target_digest: String,
    },
}

impl BrokerOperation {
    pub fn action_name(&self) -> &'static str {
        match self {
            Self::VerifyAccount => "verify_account",
            Self::OpenPullRequest { .. } => "open_pr",
            Self::GitPush { .. } => "git_push",
            Self::CommentPullRequest { .. } => "comment_pr",
        }
    }

    pub fn required_capability(&self) -> Option<&'static str> {
        match self {
            Self::VerifyAccount => None,
            Self::OpenPullRequest { .. } => Some("create_pr"),
            Self::GitPush { .. } => Some("push"),
            Self::CommentPullRequest { .. } => Some("comment_pr"),
        }
    }

    pub fn policy_action(&self) -> Option<&'static str> {
        match self {
            Self::VerifyAccount => None,
            Self::OpenPullRequest { .. } => Some("create_pr"),
            Self::GitPush { .. } => Some("push"),
            Self::CommentPullRequest { .. } => Some("create_pr"),
        }
    }

    pub fn requires_git_transport(&self) -> bool {
        matches!(self, Self::GitPush { .. })
    }

    pub fn requires_forge_cli(&self) -> bool {
        matches!(
            self,
            Self::OpenPullRequest { .. } | Self::CommentPullRequest { .. }
        )
    }
}

/// Fully specified isolated process invocation built by the broker.
/// Never contains raw secret values (secrets stay in `SecretMaterial`).
#[derive(Clone, Debug)]
pub struct IsolatedInvocationSpec {
    pub binary: String,
    pub args: Vec<String>,
    pub working_dir: String,
    pub cleared_ambient_vars: Vec<String>,
    pub isolated_env: BTreeMap<String, String>,
    pub git_identity: GitIdentity,
}

impl IsolatedInvocationSpec {
    pub fn build(
        ctx: &BindingContext,
        op: &BrokerOperation,
        target_repo: &str,
    ) -> IsolatedInvocationSpec {
        let broker_root = format!("/run/black-shores-broker/bindings/{}", ctx.binding_id);
        let working_dir = format!("{broker_root}/workdir");
        let isolated_home = format!("{broker_root}/home");
        let xdg_config = format!("{broker_root}/xdg-config");

        let mut env = BTreeMap::new();
        env.insert("HOME".to_owned(), isolated_home);
        env.insert("XDG_CONFIG_HOME".to_owned(), xdg_config);
        env.insert("GIT_CONFIG_NOSYSTEM".to_owned(), "1".to_owned());
        env.insert("GIT_CONFIG_GLOBAL".to_owned(), "/dev/null".to_owned());
        env.insert("GIT_TERMINAL_PROMPT".to_owned(), "0".to_owned());
        env.insert(
            "GIT_AUTHOR_NAME".to_owned(),
            ctx.git_identity.author_name.clone(),
        );
        env.insert(
            "GIT_AUTHOR_EMAIL".to_owned(),
            ctx.git_identity.author_email.clone(),
        );
        env.insert(
            "GIT_COMMITTER_NAME".to_owned(),
            ctx.git_identity.committer_name.clone(),
        );
        env.insert(
            "GIT_COMMITTER_EMAIL".to_owned(),
            ctx.git_identity.committer_email.clone(),
        );

        let (binary, args) = match (op, ctx.provider.as_str(), ctx.binding_role.as_str()) {
            (BrokerOperation::GitPush { ref_name, .. }, _, "git_ssh") => {
                env.insert(
                    "GIT_SSH_COMMAND".to_owned(),
                    format!(
                        "ssh -F /dev/null -o IdentitiesOnly=yes -o BatchMode=yes -o StrictHostKeyChecking=yes -i {broker_root}/transport.key"
                    ),
                );
                let remote = format!("git@{}:{target_repo}.git", ctx.allowed_host);
                (
                    "git".to_owned(),
                    vec!["push".to_owned(), remote, ref_name.clone()],
                )
            }
            (BrokerOperation::GitPush { ref_name, .. }, _, _) => {
                env.insert(
                    "GIT_ASKPASS".to_owned(),
                    format!("{broker_root}/broker-askpass"),
                );
                let remote = format!("https://{}/{target_repo}.git", ctx.allowed_host);
                (
                    "git".to_owned(),
                    vec!["push".to_owned(), remote, ref_name.clone()],
                )
            }
            (_, "github", _) => {
                env.insert("GH_CONFIG_DIR".to_owned(), format!("{broker_root}/gh"));
                env.insert("GH_HOST".to_owned(), ctx.allowed_host.clone());
                env.insert("GH_PROMPT_DISABLED".to_owned(), "1".to_owned());
                let repo_arg = format!("{}/{target_repo}", ctx.allowed_host);
                let args = match op {
                    BrokerOperation::VerifyAccount => {
                        vec!["api".to_owned(), "user".to_owned()]
                    }
                    BrokerOperation::OpenPullRequest {
                        title,
                        head_branch,
                        base_branch,
                        ..
                    } => vec![
                        "pr".to_owned(),
                        "create".to_owned(),
                        "--repo".to_owned(),
                        repo_arg,
                        "--title".to_owned(),
                        title.clone(),
                        "--head".to_owned(),
                        head_branch.clone(),
                        "--base".to_owned(),
                        base_branch.clone(),
                    ],
                    BrokerOperation::CommentPullRequest {
                        pr_number, body, ..
                    } => vec![
                        "pr".to_owned(),
                        "comment".to_owned(),
                        pr_number.to_string(),
                        "--repo".to_owned(),
                        repo_arg,
                        "--body".to_owned(),
                        body.clone(),
                    ],
                    BrokerOperation::GitPush { .. } => unreachable!(),
                };
                ("gh".to_owned(), args)
            }
            (_, "gitlab", _) => {
                env.insert("GLAB_CONFIG_DIR".to_owned(), format!("{broker_root}/glab"));
                env.insert("GITLAB_HOST".to_owned(), ctx.allowed_host.clone());
                env.insert("NO_PROMPT".to_owned(), "1".to_owned());
                let repo_arg = format!("{}/{target_repo}", ctx.allowed_host);
                let args = match op {
                    BrokerOperation::VerifyAccount => {
                        vec!["api".to_owned(), "user".to_owned()]
                    }
                    BrokerOperation::OpenPullRequest {
                        title,
                        head_branch,
                        base_branch,
                        ..
                    } => vec![
                        "mr".to_owned(),
                        "create".to_owned(),
                        "-R".to_owned(),
                        repo_arg,
                        "--title".to_owned(),
                        title.clone(),
                        "--source-branch".to_owned(),
                        head_branch.clone(),
                        "--target-branch".to_owned(),
                        base_branch.clone(),
                    ],
                    BrokerOperation::CommentPullRequest {
                        pr_number, body, ..
                    } => vec![
                        "mr".to_owned(),
                        "note".to_owned(),
                        pr_number.to_string(),
                        "-R".to_owned(),
                        repo_arg,
                        "--message".to_owned(),
                        body.clone(),
                    ],
                    BrokerOperation::GitPush { .. } => unreachable!(),
                };
                ("glab".to_owned(), args)
            }
            _ => ("blocked".to_owned(), Vec::new()),
        };

        IsolatedInvocationSpec {
            binary,
            args,
            working_dir,
            cleared_ambient_vars: AMBIENT_SCRUB_KEYS.iter().map(|k| (*k).to_owned()).collect(),
            isolated_env: env,
            git_identity: ctx.git_identity.clone(),
        }
    }

    pub fn redacted_summary(&self) -> Value {
        json!({
            "binary": self.binary,
            "argsCount": self.args.len(),
            "workingDir": self.working_dir,
            "clearedAmbientVarsCount": self.cleared_ambient_vars.len(),
            "isolatedConfigDir": self.isolated_env.get("GH_CONFIG_DIR")
                .or_else(|| self.isolated_env.get("GLAB_CONFIG_DIR"))
                .or_else(|| self.isolated_env.get("GIT_CONFIG_GLOBAL")),
            "gitAuthorName": self.git_identity.author_name,
            "gitAuthorEmail": self.git_identity.author_email,
            "gitCommitterName": self.git_identity.committer_name,
            "gitCommitterEmail": self.git_identity.committer_email,
        })
    }
}

#[derive(Clone, Debug)]
pub struct VerificationOutcome {
    pub effective_account_id: String,
    pub effective_login: String,
    pub host: String,
    pub expired: bool,
    pub sanitized_receipt: Value,
}

#[derive(Clone, Debug)]
pub enum ExecutionOutcome {
    Succeeded {
        effective_account_id: String,
        provider_ref: String,
        reconciled: bool,
        sanitized_receipt: Value,
    },
    Uncertain {
        effective_account_id: String,
        detail: String,
    },
}

#[derive(Clone, Debug)]
pub enum BrokerError {
    ExternalSetupBlocked(String),
    MissingSecretRef(String),
    ExpiredCredential(String),
    HostMismatch { expected: String, actual: String },
    AccountMismatch { expected: String, actual: String },
}

pub trait ForgeBrokerAdapter: Send + Sync {
    fn verify(
        &self,
        ctx: &BindingContext,
        spec: &IsolatedInvocationSpec,
    ) -> std::result::Result<VerificationOutcome, BrokerError>;

    fn execute(
        &self,
        ctx: &BindingContext,
        op: &BrokerOperation,
        target_repo: &str,
        idempotency_key: &str,
        spec: &IsolatedInvocationSpec,
    ) -> std::result::Result<ExecutionOutcome, BrokerError>;
}

/// Default production adapter: refuses all live calls until an explicit
/// verified external setup and broker adapter are configured.
pub struct BlockedLiveBroker;

impl ForgeBrokerAdapter for BlockedLiveBroker {
    fn verify(
        &self,
        _ctx: &BindingContext,
        _spec: &IsolatedInvocationSpec,
    ) -> std::result::Result<VerificationOutcome, BrokerError> {
        Err(BrokerError::ExternalSetupBlocked(
            "Real forge setup is blocked until verified broker credentials are provisioned; no personal CLI login or network call was attempted.".to_owned(),
        ))
    }

    fn execute(
        &self,
        _ctx: &BindingContext,
        _op: &BrokerOperation,
        _target_repo: &str,
        _idempotency_key: &str,
        _spec: &IsolatedInvocationSpec,
    ) -> std::result::Result<ExecutionOutcome, BrokerError> {
        Err(BrokerError::ExternalSetupBlocked(
            "Real forge execution is blocked until external setup is completed and verified; no network write was attempted.".to_owned(),
        ))
    }
}

/// Synthetic credential record for offline conformance testing only.
#[derive(Clone)]
pub struct FakeCredentialEntry {
    pub host: String,
    pub effective_account_id: String,
    pub effective_login: String,
    pub secret: SecretMaterial,
    pub expired: bool,
    /// When true, the first execute call for an idempotency key simulates a
    /// timed-out/uncertain provider response while creating an upstream record;
    /// the next retry reconciles it without duplicating.
    pub simulate_uncertain_once: bool,
}

#[cfg(test)]
#[derive(Clone, Debug)]
pub struct RecordedInvocation {
    pub binding_id: String,
    pub action: String,
    pub target_repo: String,
    pub spec: IsolatedInvocationSpec,
}

/// Deterministic offline fake broker for conformance tests and explicit
/// `BS_FORGE_BROKER=fake` local test runs. Uses zero network and zero files.
pub struct FakeForgeBroker {
    entries: Mutex<HashMap<String, FakeCredentialEntry>>,
    #[cfg(test)]
    invocations: Mutex<Vec<RecordedInvocation>>,
    /// Tracks (binding_id, action, target_repo, target_digest) -> provider_ref
    /// so uncertain-timeout retries reconcile instead of duplicating external writes.
    upstream_results: Mutex<HashMap<String, String>>,
    uncertain_triggered: Mutex<HashMap<String, bool>>,
    counter: Mutex<u64>,
}

impl FakeForgeBroker {
    pub fn with_default_fixtures() -> Self {
        let mut entries = HashMap::new();
        entries.insert(
            "ref://fake/github-bot".to_owned(),
            FakeCredentialEntry {
                host: "github.example.test".to_owned(),
                effective_account_id: "acct-gh-bot-1".to_owned(),
                effective_login: "black-shores-bot".to_owned(),
                secret: SecretMaterial::new("SYNTHETIC_SECRET_GH_BOT_NEVER_EXPOSE_001"),
                expired: false,
                simulate_uncertain_once: false,
            },
        );
        entries.insert(
            "ref://fake/github-bot-git".to_owned(),
            FakeCredentialEntry {
                host: "github.example.test".to_owned(),
                effective_account_id: "acct-gh-bot-1".to_owned(),
                effective_login: "black-shores-bot".to_owned(),
                secret: SecretMaterial::new("SYNTHETIC_SECRET_GH_GIT_NEVER_EXPOSE_002"),
                expired: false,
                simulate_uncertain_once: false,
            },
        );
        entries.insert(
            "ref://fake/github-bot-rotated".to_owned(),
            FakeCredentialEntry {
                host: "github.example.test".to_owned(),
                effective_account_id: "acct-gh-bot-1".to_owned(),
                effective_login: "black-shores-bot".to_owned(),
                secret: SecretMaterial::new("SYNTHETIC_SECRET_GH_ROTATED_NEVER_EXPOSE_003"),
                expired: false,
                simulate_uncertain_once: false,
            },
        );
        entries.insert(
            "ref://fake/gitlab-bot".to_owned(),
            FakeCredentialEntry {
                host: "gitlab.example.test".to_owned(),
                effective_account_id: "acct-gl-bot-1".to_owned(),
                effective_login: "black-shores-gl-bot".to_owned(),
                secret: SecretMaterial::new("SYNTHETIC_SECRET_GL_BOT_NEVER_EXPOSE_004"),
                expired: false,
                simulate_uncertain_once: false,
            },
        );
        entries.insert(
            "ref://fake/gitlab-bot-git".to_owned(),
            FakeCredentialEntry {
                host: "gitlab.example.test".to_owned(),
                effective_account_id: "acct-gl-bot-1".to_owned(),
                effective_login: "black-shores-gl-bot".to_owned(),
                secret: SecretMaterial::new("SYNTHETIC_SECRET_GL_GIT_NEVER_EXPOSE_005"),
                expired: false,
                simulate_uncertain_once: false,
            },
        );
        entries.insert(
            "ref://fake/mismatch".to_owned(),
            FakeCredentialEntry {
                host: "github.example.test".to_owned(),
                effective_account_id: "acct-unexpected-personal-999".to_owned(),
                effective_login: "unexpected-personal".to_owned(),
                secret: SecretMaterial::new("SYNTHETIC_SECRET_MISMATCH_NEVER_EXPOSE_006"),
                expired: false,
                simulate_uncertain_once: false,
            },
        );
        entries.insert(
            "ref://fake/expired".to_owned(),
            FakeCredentialEntry {
                host: "github.example.test".to_owned(),
                effective_account_id: "acct-gh-bot-1".to_owned(),
                effective_login: "black-shores-bot".to_owned(),
                secret: SecretMaterial::new("SYNTHETIC_SECRET_EXPIRED_NEVER_EXPOSE_007"),
                expired: true,
                simulate_uncertain_once: false,
            },
        );
        entries.insert(
            "ref://fake/uncertain".to_owned(),
            FakeCredentialEntry {
                host: "github.example.test".to_owned(),
                effective_account_id: "acct-gh-bot-1".to_owned(),
                effective_login: "black-shores-bot".to_owned(),
                secret: SecretMaterial::new("SYNTHETIC_SECRET_UNCERTAIN_NEVER_EXPOSE_008"),
                expired: false,
                simulate_uncertain_once: true,
            },
        );
        Self {
            entries: Mutex::new(entries),
            #[cfg(test)]
            invocations: Mutex::new(Vec::new()),
            upstream_results: Mutex::new(HashMap::new()),
            uncertain_triggered: Mutex::new(HashMap::new()),
            counter: Mutex::new(0),
        }
    }

    #[cfg(test)]
    pub fn register(&self, secret_ref: impl Into<String>, entry: FakeCredentialEntry) {
        self.entries
            .lock()
            .unwrap()
            .insert(secret_ref.into(), entry);
    }

    #[cfg(test)]
    pub fn invocations(&self) -> Vec<RecordedInvocation> {
        self.invocations.lock().unwrap().clone()
    }

    #[cfg(test)]
    pub fn upstream_count(&self) -> usize {
        self.upstream_results.lock().unwrap().len()
    }

    fn resolve(&self, secret_ref: &str) -> std::result::Result<FakeCredentialEntry, BrokerError> {
        self.entries
            .lock()
            .unwrap()
            .get(secret_ref)
            .cloned()
            .ok_or_else(|| {
                BrokerError::MissingSecretRef(format!(
                    "Secret reference {secret_ref} is not present in the offline fake broker."
                ))
            })
    }
}

impl ForgeBrokerAdapter for FakeForgeBroker {
    fn verify(
        &self,
        ctx: &BindingContext,
        spec: &IsolatedInvocationSpec,
    ) -> std::result::Result<VerificationOutcome, BrokerError> {
        #[cfg(test)]
        self.invocations.lock().unwrap().push(RecordedInvocation {
            binding_id: ctx.binding_id.clone(),
            action: "verify_account".to_owned(),
            target_repo: String::new(),
            spec: spec.clone(),
        });

        let entry = self.resolve(&ctx.secret_ref)?;
        if entry.expired {
            return Err(BrokerError::ExpiredCredential(
                "Resolved synthetic credential is expired.".to_owned(),
            ));
        }
        if !entry.host.eq_ignore_ascii_case(&ctx.allowed_host) {
            return Err(BrokerError::HostMismatch {
                expected: ctx.allowed_host.clone(),
                actual: entry.host,
            });
        }
        let secret_slice = [entry.secret.expose()];
        let detail = redact_secrets(
            &format!(
                "Verified synthetic account {} ({}) on {} via isolated {} (secret {})",
                entry.effective_account_id,
                entry.effective_login,
                entry.host,
                spec.binary,
                entry.secret.expose()
            ),
            &secret_slice,
        );
        Ok(VerificationOutcome {
            effective_account_id: entry.effective_account_id,
            effective_login: entry.effective_login,
            host: entry.host,
            expired: false,
            sanitized_receipt: json!({
                "adapter": "fake_conformance",
                "integrationMode": ctx.integration_mode,
                "secretRefKind": ctx.secret_ref_kind,
                "detail": detail,
                "invocation": spec.redacted_summary(),
            }),
        })
    }

    fn execute(
        &self,
        ctx: &BindingContext,
        op: &BrokerOperation,
        target_repo: &str,
        _idempotency_key: &str,
        spec: &IsolatedInvocationSpec,
    ) -> std::result::Result<ExecutionOutcome, BrokerError> {
        #[cfg(test)]
        self.invocations.lock().unwrap().push(RecordedInvocation {
            binding_id: ctx.binding_id.clone(),
            action: op.action_name().to_owned(),
            target_repo: target_repo.to_owned(),
            spec: spec.clone(),
        });

        let entry = self.resolve(&ctx.secret_ref)?;
        if entry.expired {
            return Err(BrokerError::ExpiredCredential(
                "Resolved synthetic credential is expired.".to_owned(),
            ));
        }
        if !entry.host.eq_ignore_ascii_case(&ctx.allowed_host) {
            return Err(BrokerError::HostMismatch {
                expected: ctx.allowed_host.clone(),
                actual: entry.host,
            });
        }
        if entry.effective_account_id != ctx.expected_account_id {
            return Err(BrokerError::AccountMismatch {
                expected: ctx.expected_account_id.clone(),
                actual: entry.effective_account_id,
            });
        }

        let target_digest = match op {
            BrokerOperation::OpenPullRequest { target_digest, .. }
            | BrokerOperation::GitPush { target_digest, .. }
            | BrokerOperation::CommentPullRequest { target_digest, .. } => target_digest.as_str(),
            BrokerOperation::VerifyAccount => "",
        };
        let dedupe_key = format!(
            "{}:{}:{}:{}",
            ctx.binding_id,
            op.action_name(),
            target_repo,
            target_digest
        );
        let secret_slice = [entry.secret.expose()];

        // Reconcile uncertain outcome first: if upstream already recorded this
        // exact target action, return the existing provider reference without
        // executing a duplicate write!
        if let Some(existing_ref) = self
            .upstream_results
            .lock()
            .unwrap()
            .get(&dedupe_key)
            .cloned()
        {
            return Ok(ExecutionOutcome::Succeeded {
                effective_account_id: entry.effective_account_id,
                provider_ref: existing_ref.clone(),
                reconciled: true,
                sanitized_receipt: json!({
                    "adapter": "fake_conformance",
                    "reconciled": true,
                    "providerRef": existing_ref,
                    "invocation": spec.redacted_summary(),
                }),
            });
        }

        let mut counter = self.counter.lock().unwrap();
        *counter += 1;
        let provider_ref = format!(
            "fake:{}:{}:{}:{}",
            ctx.provider,
            op.action_name(),
            target_repo,
            *counter
        );
        drop(counter);

        self.upstream_results
            .lock()
            .unwrap()
            .insert(dedupe_key.clone(), provider_ref.clone());

        if entry.simulate_uncertain_once {
            let mut triggered = self.uncertain_triggered.lock().unwrap();
            if !triggered.get(&dedupe_key).copied().unwrap_or(false) {
                triggered.insert(dedupe_key, true);
                let safe_msg = redact_secrets(
                    &format!(
                        "Simulated transport timeout after submission (secret {}) — reconcile before retry",
                        entry.secret.expose()
                    ),
                    &secret_slice,
                );
                return Ok(ExecutionOutcome::Uncertain {
                    effective_account_id: entry.effective_account_id,
                    detail: safe_msg,
                });
            }
        }

        let contributor_aliases = match op {
            BrokerOperation::GitPush {
                contributor_aliases,
                ..
            } => contributor_aliases.clone(),
            _ => Vec::new(),
        };
        let detail = redact_secrets(
            &format!(
                "Executed {} on {}/{} as {} using {} (secret {})",
                op.action_name(),
                ctx.allowed_host,
                target_repo,
                entry.effective_login,
                spec.binary,
                entry.secret.expose()
            ),
            &secret_slice,
        );
        Ok(ExecutionOutcome::Succeeded {
            effective_account_id: entry.effective_account_id,
            provider_ref: provider_ref.clone(),
            reconciled: false,
            sanitized_receipt: json!({
                "adapter": "fake_conformance",
                "reconciled": false,
                "providerRef": provider_ref,
                "contributorAliases": contributor_aliases,
                "detail": detail,
                "invocation": spec.redacted_summary(),
            }),
        })
    }
}

static ADAPTER: RwLock<Option<Arc<dyn ForgeBrokerAdapter>>> = RwLock::new(None);

pub fn adapter() -> Arc<dyn ForgeBrokerAdapter> {
    if let Some(a) = ADAPTER.read().unwrap().as_ref() {
        return Arc::clone(a);
    }
    Arc::new(BlockedLiveBroker)
}

pub fn install(adapter: Arc<dyn ForgeBrokerAdapter>) {
    *ADAPTER.write().unwrap() = Some(adapter);
}

#[cfg(test)]
pub fn reset() {
    *ADAPTER.write().unwrap() = None;
}

pub fn parse_env(
    raw: Option<&str>,
    allow_fake: bool,
) -> crate::Result<Arc<dyn ForgeBrokerAdapter>> {
    match raw {
        None | Some("") | Some("blocked") => Ok(Arc::new(BlockedLiveBroker)),
        Some("fake") => {
            if !allow_fake {
                return Err("BS_FORGE_BROKER=fake requires BS_AUTH_MODE=local_test_stub".into());
            }
            Ok(Arc::new(FakeForgeBroker::with_default_fixtures()))
        }
        Some(other) => Err(format!("unknown BS_FORGE_BROKER: {other}").into()),
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn secret_material_never_prints_value_and_redaction_strips_tokens() {
        let secret = SecretMaterial::new("SYNTHETIC_SECRET_UNIT_12345");
        assert_eq!(format!("{secret}"), "[REDACTED]");
        assert_eq!(format!("{secret:?}"), "[REDACTED]");
        let cleaned = redact_secrets(
            "failed with ghp_1234567890abcdef and glpat-xyz987 and SYNTHETIC_SECRET_UNIT_12345",
            &[secret.expose()],
        );
        assert!(!cleaned.contains("ghp_1234567890abcdef"));
        assert!(!cleaned.contains("glpat-xyz987"));
        assert!(!cleaned.contains("SYNTHETIC_SECRET_UNIT_12345"));
    }

    #[test]
    fn isolated_invocation_scrubs_ambient_vars_and_sets_explicit_git_identity() {
        let ctx = BindingContext {
            binding_id: "b-1".to_owned(),
            binding_version: 2,
            provider: "github".to_owned(),
            binding_role: "git_ssh".to_owned(),
            integration_mode: "git_ssh".to_owned(),
            allowed_host: "github.example.test".to_owned(),
            expected_account_id: "acct-gh-bot-1".to_owned(),
            secret_ref_kind: "fake_test_ref".to_owned(),
            secret_ref: "ref://fake/github-bot-git".to_owned(),
            git_identity: GitIdentity {
                author_name: "Bot Author".to_owned(),
                author_email: "bot-author@example.test".to_owned(),
                committer_name: "Bot Committer".to_owned(),
                committer_email: "bot-committer@example.test".to_owned(),
            },
        };
        let op = BrokerOperation::GitPush {
            ref_name: "refs/heads/feature-1".to_owned(),
            target_digest: "sha256:abc".to_owned(),
            contributor_aliases: vec!["backend-implementer".to_owned()],
        };
        let spec = IsolatedInvocationSpec::build(&ctx, &op, "acme/atlas");
        assert_eq!(spec.binary, "git");
        assert!(spec.cleared_ambient_vars.contains(&"GH_TOKEN".to_owned()));
        assert!(
            spec.cleared_ambient_vars
                .contains(&"SSH_AUTH_SOCK".to_owned())
        );
        assert!(
            spec.cleared_ambient_vars
                .contains(&"GITLAB_TOKEN".to_owned())
        );
        assert_eq!(
            spec.isolated_env
                .get("GIT_CONFIG_GLOBAL")
                .map(String::as_str),
            Some("/dev/null")
        );
        assert_eq!(
            spec.isolated_env
                .get("GIT_AUTHOR_EMAIL")
                .map(String::as_str),
            Some("bot-author@example.test")
        );
        assert_eq!(
            spec.isolated_env
                .get("GIT_COMMITTER_EMAIL")
                .map(String::as_str),
            Some("bot-committer@example.test")
        );
        assert!(
            spec.isolated_env
                .get("GIT_SSH_COMMAND")
                .unwrap()
                .contains("IdentitiesOnly=yes")
        );
    }
}
