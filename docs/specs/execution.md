# Delegation and execution

## E1 · Optional orchestration

Expose the same project, issue, assignment, decision and review operations to the web client and authorized integrations. Publish durable events with replay cursors. The first adapter lets Shorekeeper call tools over MCP and receive relevant events through a bridge. Keep Discord conversation mapping in that adapter.

A replacement coordinator reads open issues, accepted scope, current runs, prior findings, pending decisions and artifact references. Native chat history may stay with its provider. Work continues when the coordinator is offline if it already has authority and an eligible worker. New reasoning requests remain pending. A manual assignment never requires an external planner.

## E2 · Profiles, environments and skills

The owner can author profile definitions and manually assign existing agents. Only the active orchestrator can turn a definition into a new agent identity, including a temporary one. Starting another run for an existing identity does not create an agent. A profile holds role, instructions, skill references, runtime and model preferences, environment, tool requests, cost constraints and delegation limits. Save a useful temporary specialist as a named profile. Snapshot effective configuration for each run, excluding secret values.

See [Agent identities and Learnings](learnings.md) for the distinction between activity, remembered corrections and reusable skills. Only active guidance can enter the run manifest.

Use the [Skills registry](skills.md) for both managed runs and standalone distribution. Follow the [knowledge lookup order](knowledge.md#k3--resolve-uncertainty) when context is missing.

Resolve global skills, project additions and profile selections by stable key and pinned revision. Proposed precedence for conflicting versions is profile, then project, then global. Report conflicts before dispatch. Project restrictions always win. Record skill digest and origin so a retry can reproduce the configuration. Materialize only selected skills into the runtime workspace. Keep declarative entries read-only in the UI and allow exporting managed definitions for review.

Use a subissue for independently reviewable work. Use a child assignment for internal help. Inherit the parent's remaining authority, budget and depth limits. A low-cost specialist can implement a small function while a lead integrates the result. Isolate parallel edits in separate checkouts. The lead resolves conflicts and submits an integrated revision for review.

## E3 · Dispatch and execution

1. Authorize the assignment against issue scope, project policy, dependencies, requested tools and resource limits.
2. Select an online worker matching runtime, environment, capacity, data locality and credential availability. Use the always-on worker by default. Waking a desktop is a separate approved action.
3. Lease the run to one worker. Provision a private workspace and pinned environment. Record source base or input snapshot and configuration digest.
4. Stream structured events, checkpoint changes, register outputs and report terminal state. Keep logs out of the default review surface.
5. On lease loss, fence old writes and reconcile work before retrying. Preserve evidence and never retry an uncertain external action blindly.

Initial runtime order is a deterministic fake, Codex, local Ollama and a direct API path. Add Claude Code and Antigravity through separate adapters. Capabilities include streaming, session resume, steering, cancellation, tool events and usage reporting. A model endpoint may support only a bounded input/output task. A coding runtime can own its tool loop. Avoid treating them as interchangeable.

Use provider-native sign-in where supported. Verify current provider terms and account capabilities before enabling any adapter. Share no subscription tokens across workers. Keep direct API billing opt-in with explicit budgets. Reserve coordinator headroom where measurable, handle unknown limits conservatively and surface rate limits. A private local task cannot silently escalate to a cloud model.

## E4 · Recovery and supervision

Track queue delay, heartbeat, elapsed time, repeated errors, tool loops, observed usage and output progress. Distinguish long builds from stalled workers. Provide stop, retry and escalation with an explanation. Limit retries, concurrency and delegation depth. Preserve parent and previous attempt references. Surface exhausted limits in the inbox.

## E5 · Delegation authority

Shorekeeper owns primary delegation across all projects. The platform checks the active coordinator identity, never a display name or a role claimed in a prompt. Replacing the coordinator is an explicit handover. While offline, creation requests wait and existing authorized work can continue.

For a specific assignment Shorekeeper may nominate a lead and attach existing specialists to it. With at least two distinct active subagents on that roster, the lead may assign and redistribute portions of its approved work **only among those agents**. Check membership and count atomically with each delegation. Recheck before dispatch. If the roster drops below two, stop new lead delegations and return pending decisions to Shorekeeper. Preserve already-running work within its remaining authority.

Leads cannot create agents, expand their roster, appoint other leads or lend delegation authority to a child. Request missing expertise from Shorekeeper. Check runtime-native spawning and shell-launched agent processes too. Disable unsupported delegation paths for restricted runs.

## E6 · Direct communication

Show threaded agent conversations in issue Activity, including sender, recipient, time, reply chain and relevant artifact links. Allow questions across lead boundaries within the same authorized issue. For example, a frontend specialist can ask the backend specialist which error code an endpoint returns and receive a direct reply. Neither needs to acquire the other as a subagent.

Proposed delivery behavior: persist messages and deliver asynchronously to eligible sessions. A recipient can read missed messages on reconnect. Deduplicate retries. A message alone cannot start a billed run, grant access, change an assignment or publish a forge comment. Recheck issue and attachment access when delivering. Keep private learnings and credentials out of messages. Escalate unresolved blockers to the primary coordinator.

## E10 · Worktree handoff and assembly

1. **Split.** The delegator records the parent checkpoint and required contributions. Branch each parallel writer's worktree from a pinned checkpoint that includes any prerequisite edits. Investigators can use a read-only view of that checkpoint. Sequential edits can reuse a checkout after the previous writer releases its lease.
2. **Return.** On completion, seal the child result and release its writer lease. Return the worktree reference, base, exact result commit or saved snapshot, diff, test evidence and remaining concerns to the delegator. Preserve all intended edits. If workers differ, transfer the pinned result and reconstruct the checkout instead of relying on a host path. Retain recoverable results through integration.
3. **Assemble.** The delegator inspects the results, chooses an order and integrates them in its own workspace. Resolve conflicts there or send a targeted revision request to a child. Escalate unresolved decisions. Persist progress so a retry cannot apply the same result twice. A failed or missing required contribution prevents a ready-for-review handoff.
4. **Validate.** Run the relevant checks on the combined revision. Passing child tests alone cannot establish compatibility. Link the final diff, preview, checks and child results to the same integrated revision. Send that result up to the delegator's own parent or to owner review. Keep publication under separate project policy.

## Acceptance

- Give two writers overlapping edits and one reviewer read-only access. Return both worktrees to their delegator. Verify the reviewer cannot edit and the delegator can resolve the conflict without a remote push.
- Pass both child test suites and fail the combined suite. Keep the parent out of review. Resume integration after a restart without applying a result twice. After a successful fix, show one combined revision with both contributions traceable.

- Create a temporary specialist as Shorekeeper. Reject the same request from a lead, peer or replaced coordinator. An existing specialist can still run when Shorekeeper is offline.
- Give Backend Lead one subagent, then two. Reject delegation with one, allow redistribution with two and reject an out-of-roster target. Remove one before dispatch and verify the pending handoff is held.
- Exchange an API question and answer across teams. The owner sees one thread after a delivery retry. No assignment, run, inbox approval or public comment is created. A recipient who loses issue access cannot read the message.

- Disable the coordinator, run an issue manually and reconnect a different coordinator. It can recover the current state without private chat history.
- Change a global skill during execution. The active run retains its pinned revision. A new assignment can pick up the update.
- Simulate an offline desktop and a local-only PDF request. Neither wake nor cloud inference happens without the relevant authority.
- Kill a worker after upload. Reconcile the existing output, reject stale writes and avoid duplicate delivery or publication.
