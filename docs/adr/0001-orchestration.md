# ADR-0001 · Keep the orchestrator replaceable

Status: Accepted

## Context

Shorekeeper already coordinates work through Hermes and Discord. The owner may replace it, and other installations may run without it.

## Decision

Black Shores owns durable work and authorization. Coordinators plan, delegate and interact through a provider-neutral command and event contract. Integrate Hermes first through an adapter. Allow direct assignments and review without any coordinator.

## Consequences

A new coordinator can reconstruct operational context. Provider-private chat continuity is optional. Verify the same journey through manual and fake coordinator paths.
