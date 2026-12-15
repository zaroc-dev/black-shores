# Trust and operations

## T1 · Project authority

Use a per-project matrix with deny, ask and allow for each action. Evaluate authenticated actor, effective project policy, approved scope, worker constraints and current resource limits at the point of use. Deny missing capabilities. An agent's instructions cannot grant authority. Record the explanation and policy version.

Suggested starting behavior for a private installation:

| Action | Initial behavior |
| --- | --- |
| Maintain vault notes | Allow in authorized paths, ask on review-required paths and deny on read-only paths |
| Discover improvements and propose issues | Enabled per project |
| Start a self-proposed change | Ask the owner to approve scope |
| Run a previously authorized task | Allow within scope and limits |
| Create agents or change a lead’s roster | Active orchestrator only |
| Distribute work within an assignment | Lead with at least two assigned subagents, within that roster and the parent’s remaining authority |
| Message another specialist | Both agents must have issue access. Messages convey no authority |
| Send data to a new provider, wake a host or spend API budget | Ask separately |
| Push, create a PR, merge, publish and deploy | Configure each independently, default to ask |

Project rules may narrow [delegation authority](execution.md#e5--delegation-authority). They cannot promote a specialist to orchestrator.

An approval binds the actor, action, scope version, target digest and expiry. Show the planned change, risks and expected impact. A new commit, target, broader scope or revoked authority invalidates a stale grant. Reload current policy before executing. The same decision can be resolved once from the inbox or an authenticated linked channel.

Use a separate broker for external writes with the [credential registry and workflow checks](delivery.md). Give task code scoped access to its workspace. Keep forge, signing and deployment credentials outside that workspace. If a provider call times out after submission, reconcile the external state before any retry.

## T2 · Worker and preview boundaries

- Nix pins tools. Enforce filesystem, process, network and resource restrictions separately. Until isolation is tested, restrict execution to trusted fixtures. Never give untrusted builds access to the owner's home, SSH agent, host control sockets or credential store.
- Run a preview behind an authenticated gateway on a separate origin with no control-plane cookies. Restrict its upstream to a registered service and worker. Expire routes with the service. Treat active content and downloaded files as untrusted.
- Authorize every file read against the issue and workspace. Reject path traversal and symlink escapes. Render log output as text. Redact secrets before persistence or forwarding. Limit retained output and mark truncation.
- Keep provider login on the appropriate worker. Store references to secrets in configuration, never secret material in Git, the Nix store, artifact metadata or prompts.
- Protect project data with backups covering PostgreSQL and retained file objects. Test restoration, verify referenced digests and reconcile unfinished runs before dispatch resumes.

## Acceptance

- Approve merge of commit A, then replace it with B. No merge occurs until B has valid authority. A review acceptance alone grants none.
- Revoke a permission between scheduling and dispatch. The action stops with an auditable reason.
- Attempt to read a host file through a workspace symlink and access another issue through a preview. Both fail.
- Restore an installation with a pending external action. Check its upstream result before retrying.
