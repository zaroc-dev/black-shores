# ADR-0011 · One primary delegator and direct peer communication

Status: Accepted

## Context

The owner wants Shorekeeper to choose the workforce while giving leads room to distribute implementation work. Specialists also need to resolve questions across teams without routing each exchange through the coordinator.

## Decision

At most one orchestrator is active across the installation. Shorekeeper fills that role initially. Only the active orchestrator can create agents, including temporary specialists. It makes primary assignments and assigns existing subagents to leads. A lead with at least two assigned subagents may distribute work among them within its assignment. There are no independent project orchestrators.

Agents may communicate directly across teams when authorized for the issue. A conversation grants no delegation rights.

## Consequences

The role remains replaceable under [ADR-0001](0001-orchestration.md). Replacing its holder revokes the previous holder's authority. Existing agents remain available for manual assignment. The execution layer must enforce the same limits on runtime-native delegation. See [E5 and E6](../specs/execution.md#e5--delegation-authority).
