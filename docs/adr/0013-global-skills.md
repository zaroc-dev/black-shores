# ADR-0013 · Distribute skills beyond managed runs

Status: Accepted

## Context

The owner uses both Black Shores and standalone CLIs across machines. Maintaining a separate copy of the same skill for each environment causes drift.

## Decision

Maintain one registry of versioned global, project and specialist skills. Make global skills available to supported standalone CLIs on enrolled machines, including when launched outside Black Shores. Preserve owner review for agent-generated skills.

## Consequences

Adapters expose compatible skills in each runtime's native format. Track distribution separately from execution. Protect unrelated local files and report unsupported features. See the [skills specification](../specs/skills.md).
