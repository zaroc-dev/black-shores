# ADR-0019 · Make delivery automation configurable per project

Status: Accepted

## Context

The owner wants to delegate more work in some projects and retain individual decisions in others.

## Decision

Support reusable declarative workflows. Projects choose which steps are automatic, require a decision or are disabled. Keep review acceptance distinct from permission to perform an external action under [ADR-0004](0004-revisions.md).

## Consequences

An acceptance event can satisfy one workflow condition. Each subsequent action requires its own effective authority and current evidence. See [F3](../specs/delivery.md#f3--delivery-workflows) for proposed presets and issue-level adjustments.
