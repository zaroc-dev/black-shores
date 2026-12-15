# ADR-0015 · Give the delegating agent responsibility for integration

Status: Accepted

## Context

Parallel implementation benefits from independent worktrees. Investigations and reviews often need only a shared view of the same source. The owner should be able to review the combined change without assembling the agents' contributions.

## Decision

Keep a persistent integration workspace for the issue. The delegating agent chooses how to share work within its existing authority. Give parallel writers separate worktrees by default. Share read-only access for investigation and review, or reuse a checkout sequentially under an exclusive write lease.

Return each completed worktree and its pinned result to the agent that delegated that work. That agent owns assembly, conflict resolution, validation and the integrated handoff. Apply the same rule at each delegation boundary allowed by [ADR-0011](0011-delegation.md).

## Consequences

The final review covers a specific integrated revision. Child results remain inspectable. Local integration grants no authority to push, merge a PR or deploy. Branch publication policy and the sandbox backend remain separate decisions. See [the handoff workflow](../specs/execution.md#e10--worktree-handoff-and-assembly).
