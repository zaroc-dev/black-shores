# ADR-0002 · Adopt Rust, PostgreSQL, SvelteKit and Nix

Status: Accepted

## Context

Process management, streaming and reproducible deployments matter. The owner wants a familiar web stack and a Rust backend.

## Decision

Use Rust with Axum, PostgreSQL, SvelteKit with TypeScript and Nix for development and packaging. Target desktop browsers first and keep the API usable by future clients.

## Consequences

Provide a flake development shell and reproducible local tests. A native mobile app and hosted multi-tenant infrastructure are deferred. Query library, UI kit and transport remain implementation choices.
