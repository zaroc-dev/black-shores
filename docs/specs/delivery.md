# Forge identity, credentials and delivery

## F1 · Attribution

In repository settings, show the selected forge host, account, Git author and committer name and email, and whether assignment intake is enabled. Recommend a dedicated agent account. Allow an explicitly chosen existing account. Never silently inherit a developer's personal Git identity or CLI login. When the account doubles as the owner's ordinary account, keep assignment intake opt-in so personal assignments do not automatically start agent work.

For a new agent commit, use the configured Git name and email and add a [Git trailer](https://git-scm.com/docs/git-commit) using a stable, public-safe specialist alias. Proposed format:

```text
Handle duplicate webhook deliveries

Black-Shores-Agent: backend-implementer
```

Record the authenticated producer, issue, assignment, run, repository and commit ID internally. Track the account used for push separately. A commit message is descriptive and cannot prove identity or grant authority. Preserve human and upstream commit authorship. For new integrated commits, identify the integrating agent and retain each source contribution. For a Black Shores squash, include distinct contributor aliases and retain the original commit mapping. If a forge rewrites the final message, reconcile the returned commit ID against the PR and retain attribution internally.

## F2 · Credential registry

Store a reference to a secret or isolated CLI login with a label, provider, allowed host, expected account ID, permitted repositories, capabilities, expiry and status. Expose account verification, rotation, revocation and last-use metadata to the owner. Never return the value through the registry API. Support separately scoped SSH or HTTPS Git transport credentials. A forge CLI login does not by itself establish the Git transport identity.

The proposed first adapter runs [gh](https://cli.github.com/manual/gh_help_environment) or [glab](https://docs.gitlab.com/cli/auth/login/) in the trusted broker with an isolated configuration and explicitly selected host and repository. Use a broker-owned login or a scoped secret reference, for example a runtime file provisioned by agenix or sops-nix. Do not copy the owner's CLI configuration into a worker checkout.

1. An agent requests a typed action such as opening a PR against a named target. It receives no arbitrary authenticated shell.
2. Check project authority, current target, requested capability and credential binding. Resolve the credential only in the broker. Clear unrelated ambient login variables and use a trusted working directory. Verify the effective remote account. Stop on mismatch or expiry.
3. Execute the allowed operation. Record actor, binding version, target and sanitized provider receipt. Reconcile uncertain outcomes before retry. Never fall back to another account. Rotation and revocation apply to queued actions.

## F3 · Delivery workflows

An owner selects a versioned template in project settings and previews its effective actions, accounts and required checks. A workflow handles events and records each step separately. Example presets for discussion:

| Preset | Push and open PR | Merge | Deploy staging | Deploy production |
| --- | --- | --- | --- | --- |
| Local review | Off | Off | Off | Off |
| Prepare PR | Automatic | Ask | Off | Off |
| Deliver to staging | Automatic | After configured checks | After merge | Ask after smoke tests |

Proposed per-issue control: inherit the project default or choose a more restrictive plan. To delegate more, the owner explicitly selects another permitted template or grants a specific exception. Show the difference before saving. An agent cannot raise its own permissions. Project denials and upstream protections remain binding.

Example sequence for a project that requires review:

1. Push the integrated head and open the PR when authorized. Wait for acceptance of the required revision, independent review and required CI on that same head. Conditions may arrive in any order.
2. Read the current head again and request a conditional merge for that exact commit. On a head change, invalidate stale evidence and pause. If the adapter cannot enforce the target, require manual handling.
3. Capture the merge result, deploy its verified build to staging and run smoke tests. For production, show the exact tested build, destination and account in the inbox. Promote only that build under current authorization.

Acceptance itself records only a review. A separately enabled workflow consumes the event. Without one, no delivery follows. Recheck authority before every side effect. Deduplicate deliveries by workflow instance, step and target. Pause on conflicting evidence, revoked authority or uncertain provider outcomes. Keep issue completion separate.

## Acceptance

- Two specialists use one account. Verify distinct trailers and internal attribution after squash. A forged trailer cannot change recorded authorship.
- Configure an existing personal account with intake off. A normal assignment starts nothing. A missing binding or unexpected CLI account blocks writes without fallback.
- Replay acceptance and CI in both orders. Local review makes no external call. The staging template merges once only when all conditions match. A new head prevents the stale merge.
- Revoke a binding after scheduling or fail smoke tests. No production action runs. A retry reconciles any existing external result first.
