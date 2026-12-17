# Build plan

Proposed delivery order. Each slice must work without the later integrations. Reference IDs point to the [board](specs/board.md), [review](specs/review.md), [execution](specs/execution.md) and [trust](specs/trust.md) specifications.

## 0 · Reproducible starting point

Create a flake and commit its lock file. Supply Rust, Cargo, formatting and lint tools, Node, a pinned package manager and PostgreSQL. Start a local disposable database under an ignored directory. Bind development services to loopback. Keep the owner identity stub restricted to local tests. Document clean startup, shutdown and database reset.

Proposed layout is apps/web for SvelteKit, apps/server for Axum, apps/worker for the worker and crates/protocol for shared messages once a second executable needs them. Keep one Cargo workspace and one migration history. Add CI for formatting, types, unit tests, migrations on a clean database and a browser smoke test.

**Exit test.** On a clean checkout, enter the development shell, migrate an empty database, start the services and load a page showing database readiness. Repeat after restarting without reinitializing state. No provider account is needed.

## 1 · Review a result from the board

Build [H1–H4](specs/home.md) with fixture conversations and decisions, then B1, B2, R1–R3 and E1 for one local owner. This is the first useful demo.

1. Add only the migrations required for a local workspace and owner, projects, issues, scopes, a seeded fake profile, assignments, runs, artifacts, retained files, revisions, reviews, domain events and command receipts.
2. Exercise inline expansion and child-only filtering with the mixed-status parent from [B1](specs/board.md#inline-subissues). Create and prioritize an issue, assign the fake profile and show progress after browser refresh. Use a deterministic fixture with two versions of a small HTML app and a second Markdown report. Serve only trusted fixtures in development.
3. Open the card to preview v1, request a narrower sidebar and compare v2 with v1. Keep the original feedback. Build a global feed containing the app and report.
4. Accept v2 and verify the issue is still in review. Complete it explicitly. Test stale tabs and duplicate submissions.

**Exit test.** Automate the [minimal fixture](data-model.md#minimal-fixture) in a browser with all provider connections disabled. Restart the server between feedback and review. Show that neither acceptance nor completion makes an external call.

**Manual planning additions.** Still without a coordinator or profiles: projects, epics, material scope edits and explicit same-project prerequisites. The issue overview shows the current scope, acceptance criteria and prerequisites with their statuses. A scope edit creates a new immutable scope and returns the issue to Backlog, so an earlier acceptance cannot complete it. A prerequisite edit keeps the scope. Open prerequisites block authorization, runs, requested changes and completion on the server. The real-API browser test `apps/web/tests/issue-planning.slice1.spec.ts` covers lost responses and replays, new intents, validation and stale drafts, cycles, blocked dispatch, active-run and archive locks, restart persistence and a narrow screen.

## 2 · Run real work on the Ubuntu worker

Run the [project shell trial](specs/environments.md) with trusted fixtures before selecting a backend. Implement E2–E4, T2 and the workspace tabs of R1. Pin one global and one project skill. Introduce a worker lease, isolated checkout, controlled preview gateway, event replay, diff, file explorer and debugging timeline. Verify access controls before exposing private data or running untrusted tasks. Add Codex first, then a local Ollama report fixture. Keep a fake for CI.

**Exit test.** Interrupt a worker, reconnect the browser and recover the same issue. Reject stale events. Verify preview isolation and retained files after cleanup. Run an opt-in provider smoke test with a small authorized task.

## 2a · Recheck an application revision

Implement [R4–R6](specs/previews.md) starting with the existing fixture, an interactive preview and paired screenshots. Test element selection and fallback behavior. Evaluate devenv and the full browser independently.

**Exit test.** Keep a review alive after its agent exits. Reopen an earlier revision alongside the current one and verify isolated state, independent teardown and screenshot comparison after shutdown.

## 3 · Work through Shorekeeper

Implement the [contract](contracts.md) through an MCP adapter and durable event delivery. Add B4, T1, [E5 and E6](specs/execution.md#e5--delegation-authority), and policy-gated proposals. Exercise [E10](specs/execution.md#e10--worktree-handoff-and-assembly) with two conflicting contributions and a failing combined test. Test the one-to-two member threshold, cross-team messaging and revocation on coordinator handover. Connect the existing Hermes deployment without taking over its lifecycle. Verify that primary reset rotates the coordinator session and that delayed replies stay on the original thread. Map a Discord thread to an issue and send a single decision to both surfaces.

**Exit test.** Approve proposed work once, deliver the event twice, disconnect Shorekeeper and complete review manually. A replacement coordinator recovers outstanding work from Black Shores.

## 3a · Learn from corrections

Implement [L1–L4](specs/learnings.md). Link profiles to stable specialist actors from the first seeded profile. Start with shared project solution search, automatic private learning capture and the owner’s Learnings panel. Test that a peer can retrieve the solution but cannot read the correction. Add deduplicated skill drafting and owner review once the inbox is available.

**Exit test.** Run the same PR task before and after an edited skill approval. Show the changed context and confirm an unrelated task receives none of that guidance. Repeat with a stale approval and a second project.

## 3b · Share knowledge and distribute skills

Implement [K1–K4](specs/knowledge.md) and [S1–S2](specs/skills.md). Use the example vault for literal search and clarification tests. Start distribution with temporary CLI homes and synthetic bundles before opt-in tests on enrolled devices.

**Exit test.** Resolve one question locally, one through a translated keyword and one through the inbox. Verify an unrelated standalone CLI session discovers a global skill while offline, then test rollback and local conflicts. No private note or draft appears in the bundle.

## 4 · Connect forge intake and delivery

Implement B3 and [F1–F3](specs/delivery.md) for one forge, then reuse the conformance suite for the other. Add assignment intake, optional mentions, public updates and PR links. Gate each push, merge, publish and deployment independently. Start with a fake forge and an explicit test repository before enabling real writes.

**Exit test.** An enabled assignment creates one issue. Verify a two-agent squash, account mismatch, revoked binding and restrictive issue override. A private comment never leaves the platform. A changed commit invalidates approval. A lost provider response is reconciled without a duplicate write.

## 4a · Run a personal routine

Implement [A1–A3](specs/automations.md) with a fake clock, fixture offers and a fake coordinator. Start with a prompt-only manual run, then add a weekly trigger, verified CI event and optional ordered steps using the existing inbox and delivery service.

**Exit test.** Replay a scheduled slot and a CI event. Observe one report and one linked investigation. Verify a paused routine stays idle and a changed release draft cannot pass an old approval.

## 5 · Make the installation portable

Package server and worker separately, provide Ubuntu systemd examples and NixOS modules, add desktop registration with wake approval and exercise backup and restore. Document local secret references and operational limits. Expand runtime adapters and artifact viewers as real projects require them.

**Exit test.** Restore the project, revisions, decisions and pending work on a fresh installation. Verify no remote host wakes and no external action repeats during recovery.

## Later product work

Specialized viewers, native mobile clients and hosted operation each need their own brief. A domain-specific student product is outside this roadmap.
