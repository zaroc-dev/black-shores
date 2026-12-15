# ADR-0020 · Define automations with prompts and optional rules

Status: Accepted

## Context

A personal research request can leave the method to Shorekeeper. A release may require specific checks and a decision before publishing. Both should be easy to initiate.

## Decision

Use a natural-language prompt as the primary definition. Add structured triggers, limits, required outputs and ordered steps when the owner needs predictable behavior. The active coordinator plans the remaining work. Black Shores enforces the declared rules and project policy. Reuse [delivery workflows](0019-delivery.md) for controlled external actions.

## Consequences

A prompt can stand alone for a manual routine. Scheduled and event-driven work has an explicit machine-readable trigger. No visual workflow editor is required. See the [automation specification](../specs/automations.md) for examples and proposed defaults.
