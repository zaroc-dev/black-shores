# ADR-0016 · Keep interactive previews available throughout review

Status: Accepted

## Context

The owner needs to try the integrated application, compare iterations and revisit older behavior. A coding run can end well before review begins.

## Decision

Keep the current interactive application preview running throughout its review. Stop it when that review ends. Support starting a retained revision again between iterations. Compare agent-provided before and after screenshots side by side. Support element-specific comments where the application permits them.

## Consequences

Manage preview lifetime separately from agent execution and issue completion. Retain the exact inputs required to relaunch the reviewed revision. A full embedded browser is an experiment. See [R4–R6](../specs/previews.md).
