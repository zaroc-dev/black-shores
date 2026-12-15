# ADR-0009 · Keep agent identities persistent and learning selective

Status: Accepted

## Context

An agent should remember corrections and find relevant solutions after its session ends. Replaying a growing history consumes context and can carry unrelated advice into new work.

## Decision

Give saved specialists a stable identity, avatar and activity history across sessions. Keep short, issue-linked solution notes available for lookup. Use **Learnings** for concise corrections that describe what to avoid and what to do instead. Select only relevant instructions within a bounded context budget.

Agents can recognize repeated owner feedback and draft reusable skills. Check existing skills first and let the owner review and edit the wording before activation.

## Consequences

Track sources, scope and effective versions. A new assignment can reuse approved guidance without replaying prior conversations. A change of model leaves the specialist's identity intact. See the [feature specification](../specs/learnings.md) and [ADR-0010](0010-learning-visibility.md) for automatic activation and visibility rules.
