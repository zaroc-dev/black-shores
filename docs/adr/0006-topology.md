# ADR-0006 · Start with a modular server and a separate worker

Status: Proposed

## Context

A single always-on server can run the initial installation, with optional remote compute.

## Decision

Keep domain modules in one server. Workers connect outbound and lease work. Use PostgreSQL for state, leases, durable events and an outbox. Store retained bytes on disk behind a storage interface. Start with HTTP commands and SSE for browser updates.

## Consequences

Avoid an extra queue service initially. Measure event volume, lease contention and replay latency before splitting services. Worker fencing and backup coordination need integration tests.
