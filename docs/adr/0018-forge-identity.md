# ADR-0018 · Separate the forge account from agent attribution

Status: Accepted

## Context

Multiple specialists can contribute through the same GitHub or GitLab account. Some owners have no separate account for automation.

## Decision

Recommend a dedicated automation account and allow an explicitly selected existing account. Use the configured Git identity on agent-created commits. Include the contributing specialist's attribution in Git and track the authenticated actor, run and contribution internally. Manage credential references centrally and support gh and glab as forge adapters.

## Consequences

The visible account alone cannot identify a specialist. Preserve the internal record through rebases and squash merges. Separate identity selection from authority to act. See [F1–F2](../specs/delivery.md).
