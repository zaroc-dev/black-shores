# Working in Black Shores

Read [the brief](docs/product.md), [decision register](docs/adr/README.md) and [build plan](docs/build-plan.md) before changing architecture or starting a slice. Follow the relevant feature spec and its acceptance scenarios. The repository contains a persistent prototype with a PostgreSQL-backed API, owner sign-in and a separate browser-storage demo. Development and tests use deterministic fixtures (`BS_FIXTURES=demo`), not real agent providers; deployments start empty and never load fixtures. A request to refine the design does not authorize implementation.

## Decision discipline

- The owner's latest explicit direction takes precedence. Update affected specs, contracts, model and tests together. Record unresolved product choices in [questions](docs/questions.md).
- Accepted ADRs establish constraints. Proposed ADRs are working recommendations. When changing an accepted decision, add a superseding ADR and link both records. Keep deployment examples out of domain defaults.
- Scope changes to the requested slice. Do not generate placeholder services, adopt a license, push a remote, publish or spend provider credits as part of setup.

## Engineering boundaries

- Preserve a complete manual flow with no external orchestrator. Keep Hermes, Discord, individual model names and personal hostnames in adapters or local configuration. Prove the generic path with a fake adapter.
- Every mutation goes through the same authorization and domain checks, whether it comes from UI, worker, orchestrator or webhook. Derive the actor from authenticated context. Treat external comments, generated files and logs as untrusted input.
- Bind reviews to immutable revisions and side effects to the exact approved target. Test duplicate deliveries, stale versions, interrupted runs and permission changes. A successful process exit does not imply acceptance.
- Never commit credentials, private prompts, live task data, machine-specific paths or generated workspaces. Use synthetic fixtures. A Nix shell supplies tools, not isolation.
- Give new behavior a reproducible local test with no subscription, live account or external write required. Keep real provider tests opt-in. Include the commands and results in the handoff. Report anything untested.

## Current checks

Enter `nix develop`, install with `npm --prefix apps/web ci` and launch with `tools/dev`. Run `tools/dev migrate` for migrations alone and `tools/dev stop` to stop the database. Format with `cargo fmt` and `npm --prefix apps/web run format`. Run `tools/check` for documentation, lint, isolated database tests, type checks, builds and browser tests. Inspect the diff. See [the README](README.md) for individual commands and the browser prerequisite. Keep the standalone demo and SvelteKit route on the same components.
