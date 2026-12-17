# Black Shores Product Completion Implementation Plan

> **For Hermes:** Use subagent-driven-development skill to implement this plan task-by-task. Preserve the owner’s allocation: **Claude Code frontend, agy backend**; use another installed, authenticated agent only when quota-limited. Never copy subscription credentials between harnesses.

**Goal:** Deliver the usable self-hosted application described by the product brief, accepted ADRs and feature specifications, including user-created projects/epics, actual Shorekeeper conversation, real bounded execution and retained review—not another fixture-only handoff.

**Architecture:** Extend the existing Rust/Axum domain/API and PostgreSQL migration history, with SvelteKit consuming persistent commands. Keep coordinator/runtime/forge adapters replaceable; add a separate outbound worker only with tested confinement, fenced leases and independent preview lifetime. Unknown external APIs require discovery and fake conformance before implementation; this plan deliberately does not invent endpoints or speculative code.

**Tech Stack:** Rust, Axum, PostgreSQL, SvelteKit, TypeScript, Nix; existing native authenticated agent installations behind explicit adapters.

---

## Authority and scope

This audit owns only this file and `.local/delivery/requirements.json`. It makes no implementation edits, accepts no proposed ADR, commits nothing and authorizes no push, forge write, credential change, global configuration change, host wake or hosting change. Preserve the dirty `feat/first-prototype` tree and other workers’ changes. Future implementation paths below are instructions for subsequent scoped work, not changes made by this audit.

The full documented experience is the target. Roadmap slice order is proposed and is reprioritized here to address owner-visible gaps first; it is not permission to drop later acceptance scenarios. Accepted constraints remain binding. Proposed defaults, model/contract drafts and experiments require explicit resolution or evidence, not quiet promotion to accepted decisions. No Organization entity, billing or tenant administration is required. Native mobile, offline synchronization, full IDE and specialist viewers remain explicitly deferred; license is open.

**Network gate:** retain loopback-only owner stub until real authentication is tested. Reach the installation over authenticated LAN/VPN with authenticated browser/service identities and a separate authenticated preview origin. Do not “solve access” by rebinding the unauthenticated stub. SSH-forwarded loopback is a development workaround, not full remote usability acceptance.

## Audit result and inventory

The current API implements trusted deterministic HTML/Markdown fixture runs, not actual agent execution. It has six issue commands, seeded projects and a fake profile. `api.rs` exposes no project/epic/profile/conversation mutation, worker lease or integration service. `Editor.svelte` project/epic handlers mutate arrays; `Directory.svelte` hides creation forms in HTTP mode. `fake.rs` returns an offline fixed conversation; `Workspace.send()` generates browser-demo canned replies. None is live Shorekeeper chat.

Strong existing foundations: PostgreSQL-backed issue creation/priority/order/one-level parents, current-head immutable revisions and reviews, idempotency receipts, explicit acceptance versus completion, retained trusted fixture bytes, a no-Git report path, UI loading/retry/stale-intent handling and startup/shutdown isolation. These must be preserved while removing fixture restrictions intentionally, not by opening the file-serving guard to arbitrary untrusted content.

Programmatic inventory (headings/rows/bullets, not estimates):

| Inventory | Count |
| --- | ---: |
| Required source files: AGENTS, four core documents, ADR directory and specs | 39 |
| Numbered ADRs / separate register | 21 / 1 |
| Accepted / Proposed ADRs | 16 / 5 |
| Feature specification files / unique feature IDs | 12 / 42 |
| Acceptance bullets / additional E9 actual-host trial cases | 56 / 5 |
| Total uniquely assigned acceptance/trial IDs | 61 |
| Exact source units mapped with line ranges and disposition | 592 |
| Draft logical entities / currently present fixture tables | 73 / 15 |
| Contract rows / named operations after splitting grouped names | 48 / 65 |
| Dependency slices | 14 |
| Fully signed-off product features | **0** |

A source unit is a paragraph, list item, fenced example or table data row. The 592 count includes labeled rationale, register metadata and examples; it is **not** a claim of 592 independent accepted requirements. The private JSON contains every exact source unit, evidence IDs, TODO, dependency slices, source SHA-256, 73 entity assessments and 48 proposed contract row mappings. Feature IDs come from docs. `BOARD-AC-01`-style IDs and `ENVIRONMENTS-TRIAL-01`-style IDs are newly assigned audit identifiers because upstream acceptance bullets have no individual IDs.

### Evidence and verification limits

- Read all 39 required files, including all 21 numbered ADRs and their register, all 12 specifications, and current API/schema/UI/test evidence. Also inspected README, API description, open questions, build/check configuration and representative UI/backend test bodies.
- Executed `npm --prefix apps/web test -- --list`: **50** cases, comprising kit 23, standalone 23 and API 4. Thirteen browser-storage demo cases run in each of two projects; ten HTTP mock cases run in kit and intentionally skip in standalone; four cases exercise the real local API **with deterministic fixtures**.
- The parent’s reported full `tools/check` result is 40 passes/10 intentional skips. This audit independently verifies that inventory, **not** a fresh complete suite execution. Demo tests of profiles, routines, learning, conversations and worktree assembly do not prove corresponding services exist. The test titled H1–H4 explicitly asserts the live composer is disabled.
- Executed `python3 tools/check_docs.py`: 44 Markdown files/21 ADRs before this addition; **46 Markdown files/21 ADRs passed afterward**, including the parent’s concurrently added mandate plan. `git diff --check` passed and `git check-ignore` confirms the private ledger is ignored. The exact embedded validator passed for inventories, raw-byte SHA-256 snapshots, evidence references and dependency graph; source-line coverage was independently asserted. No live coordinator send, provider spend, actual sandbox trial, forge write, LAN/VPN exposure or installation restore is claimed.

## Decision completeness register

Delivery assessments do not change decision status. The exact ADR Decision/Consequences paragraphs remain separate mapped source units in the ledger.

| ADR | Status in source | Current delivery gap |
| --- | --- | --- |
| ADR-0001 | Accepted | Manual fixture path exists; replaceable live coordinator/MCP/event replay and recovery not implemented. |
| ADR-0002 | Accepted | Chosen development stack present; reproducible packaging/server-worker deployment remains incomplete. |
| ADR-0003 | Accepted | Projects/issues/one-level children and no-Git report fixture; no persistent epic graph or selective GitHub/GitLab links. |
| ADR-0004 | Accepted | Strong immutable fixture review and explicit completion core; general storage, policy and external exact-target broker missing. |
| ADR-0005 | Accepted | One seeded fake profile; no interchangeable real runtimes, versioned skill/environment resolution or verified wake/isolation boundary. |
| ADR-0006 | Proposed | Monolithic Axum plus in-process fake and DB blobs only; separate outbound worker, leases/outbox/storage abstraction/SSE remain proposed work. |
| ADR-0007 | Proposed | Optimistic scope/head checks only; versioned action policies, decisions and uncertainty reconciliation missing. Do not silently accept the proposal. |
| ADR-0008 | Proposed | Automatic local workspace seeded, navigation has no organization layer; this is a partial implementation of a still-proposed decision, not approval. |
| ADR-0009 | Accepted | Seeded identity and demo controls only; durable experience/corrections/guidance selection and skill drafting absent. |
| ADR-0010 | Accepted | No private learning or shared experience tables/ACLs; demo approval must not become per-learning approval requirement. |
| ADR-0011 | Accepted | No coordinator binding/generation/roster/delegation/messages; active coordinator-only creation and two-member rule unimplemented. |
| ADR-0012 | Accepted | Example files and literal search documentation only; authorized filesystem vault/update/clarification services absent. No embeddings needed. |
| ADR-0013 | Accepted | Demo registry only, no published bundles or standalone CLI distribution. |
| ADR-0014 | Proposed | Development shell is not isolation; Nixpak/Bubblewrap trial unrun and no backend selected. |
| ADR-0015 | Accepted | Assembly text in demo only; no sealed worktree return, cross-host transfer, checkpoint or combined validation. |
| ADR-0016 | Accepted | Static trusted HTML fixture is not a service with review lifetime; screenshots/rechecks/cooperative element comments not implemented. |
| ADR-0017 | Proposed | No service-definition adapter or isolation trial; devenv must remain optional/proposed. |
| ADR-0018 | Accepted | No forge account/credential/contribution storage or real broker; credentials page is illustrative. |
| ADR-0019 | Accepted | Acceptance separated from completion in fixture; configurable durable delivery workflow and independently gated actions missing. |
| ADR-0020 | Accepted | Browser-storage prompt routine simulation only; persistent trigger/occurrence/rules service absent. |
| ADR-0021 | Accepted | Browser demo primary reset only; persistent provider-backed primary/dedicated identity and late-reply/session routing missing. |

## Feature completeness map

`partial_fixture` means some durable behavior exists inside the trusted slice; `demo_only` means browser-storage illustration; `example_only` means a documentation example; `missing` means no sufficient product implementation was found. None means accepted completion. Each row’s exact clauses, examples, negative conditions and all associated acceptance IDs are retained in the JSON rather than replaced by the summary.

| Feature | State | Concrete remaining work | Slices |
| --- | --- | --- | --- |
| A1 · Describe a routine | demo_only | Persist prompt-only routine/project/version with editable interpreted rules, clarification and coordinator-independent stored definition; preview never dispatches. | PC-13 |
| A2 · Examples | demo_only | Exercise sourced weekly fixture offers and store clarification, verified failed-CI investigation, manual release draft/revision gate with no-publish default; no invented offers or live-success labels. | PC-13, PC-12 |
| A3 · Trigger, execute and observe | demo_only | Durable manual/schedule/timezone/event trigger occurrences/steps/outbox, fake-clock DST/slot dedupe, edit/stop/pause/history/overlap/recovery and current-authority recheck. | PC-13 |
| B1 · Plan work | partial_fixture | Add persistent projects/epics, issue edit/new material scope, graph dependencies/validation and root epic inheritance; complete manual planning/filter/list navigation with stale-write and child-only assignee tests. | PC-02 |
| B2 · Track status | partial_fixture | Finish authorized transition/state machine for real queue, stop/cancel/failure/block-resume, concurrent start/reorder and reduced-motion/touch controls; retain accept/complete separation. | PC-02, PC-07, PC-05 |
| B3 · Selective forge integration | missing | Implement selective authenticated GitHub AND GitLab intake, stable links, dedupe/delayed reconcile, public visibility, sync errors and upstream closure/unassignment pause. | PC-11, PC-12 |
| B4 · Inbox | partial_fixture | Use one authoritative decision from inbox and opt-in linked Discord channel; approval cannot duplicate assignments or broaden target. | PC-05 |
| F1 · Attribution | missing | Explicit stable forge account/Git author/committer configuration and public-safe agent attribution; internal producer/run/contribution maps survive rebase/squash, no ambient identity. | PC-11, PC-12 |
| F2 · Credential registry | demo_only | Trusted typed broker with secret references/isolated CLI config, account/scope verification, expiry/rotation/revocation/audit and uncertain response reconciliation; task never obtains authenticated arbitrary shell. | PC-11, PC-12 |
| F3 · Delivery workflows | demo_only | Versioned project workflow templates/issue restrictive overrides; exact-target independent review/CI/accept gates, conditional merge/build staging/prod receipts, permissions recheck and no duplicate external actions. | PC-12, PC-05, PC-11 |
| E7 · What a task sees | missing | Resolve default/named project flake shell or pinned operator fallback; private homes/scratch, no repo document tasks and reusable checkout only with fresh exclusive lease. | PC-06, PC-07 |
| E8 · Execution boundary | missing | Prove restricted provisioning BEFORE shell hooks, confined file/git/shell paths, runtime login separation, no host daemon, home, SSH-agent or control-socket access, network/resource policy and cancellation cleanup. | PC-06 |
| E9 · Trial and decision criteria | missing | Run all five documented real-host fixture trials and record kernel/namespace restrictions, cold/warm timing/disk/cleanup; compare Nixpak and Bubblewrap; fail closed or propose VM. | PC-06 |
| E1 · Optional orchestration | partial_fixture | Expose actor-authorized shared domain service to manual UI and MCP coordinator; durable replay/outbox, reconnect snapshot/handover, authorized offline work and pending reasoning requests. | PC-03, PC-05, PC-07 |
| E2 · Profiles, environments and skills | partial_fixture | Owner authors definitions; active coordinator alone creates persistent/temporary identity; immutable profile versions/skills/env/limits and per-run pinned guidance; managed/declarative export and conflicts. | PC-04, PC-07, PC-10 |
| E3 · Dispatch and execution | missing | Worker capability queue, pinned manifest and fenced lease; real adapters with native authentication, cancellation/events/usage limits; no cloud or wake escalation; separate runtime capabilities and opt-in paid budgets. | PC-06, PC-07 |
| E4 · Recovery and supervision | missing | Monitor lease/progress/usage without treating long builds as stalls; stop/retry/escalation, bounded attempts/concurrency/depth, lost-output reconcile and inbox limits. | PC-07, PC-05 |
| E5 · Delegation authority | missing | Enforce one coordinator generation, agent-create/roster restrictions and atomic two-member lead delegation; recheck dispatch/revocation and fence runtime-native spawning. | PC-04, PC-05, PC-07 |
| E6 · Direct communication | demo_only | Persist authorized peer message/reply chains, attachments and async reconnect delivery; retry dedupe/revocation/privacy; sending never dispatches, approves or publishes. | PC-05 |
| E10 · Worktree handoff and assembly | demo_only | Pin separate writer/read-only worktrees, seal results back to original delegator, transfer across hosts without local paths, recover integration checkpoint and require combined validation before parent review. | PC-07, PC-08 |
| H1 · Start with a conversation | partial_fixture | Replace offline transcript with persisted authenticated sends to the existing coordinator; reflect adapter availability; no auto briefing on page load. | PC-03, PC-01 |
| H2 · Collapsible left navigation | partial_fixture | Persist navigation/context/drafts with actual scoped destinations, configurable owner/coordinator labels; replace illustrative infrastructure destinations as services land. | PC-02, PC-03, PC-13 |
| H3 · Right-hand inbox | partial_fixture | Persist inbox grouping and thread/iteration links; exact-target decision resolution, stale conflicts, cross-channel dedupe and focus/draft restoration. | PC-05, PC-03 |
| H4 · Conversation lifetime | demo_only | Persist thread history/branch/drafts, one primary; transactional idempotent /new with fresh provider session, late-reply routing, stale-send rejection and channel privacy. | PC-03 |
| K1 · Write together | demo_only | Build filesystem-authoritative scoped Markdown tree/editor/render/backlinks/attachments/revisions and external-edit/digest conflict detection; enforce reads before counts/links. | PC-10 |
| K2 · Proposed Markdown convention | example_only | Preserve optional/unknown/malformed frontmatter and relative links; literal alias search on authorized files without requiring metadata or embeddings. | PC-10 |
| K3 · Resolve uncertainty | example_only | Implement project-first then authorized literal fixed-string vault excerpts with path/line/digest; deduped clarification/inbox resume, conflict sources and distinguish failure from zero results. | PC-10, PC-05 |
| K4 · Maintain the vault | demo_only | Scoped vault operations outside task shell mounts with dedicated skill, existing-note search, actor/source/diff/history/rollback and digest recheck; review/read-only/write rules and returned note link. | PC-10 |
| L1 · A specialist across sessions | demo_only | Stable specialist identity/activity/avatar with model changes, temporary promotion and distinct copies; implement authorized Activity/Experience/Learnings/Skills views. | PC-04, PC-10 |
| L2 · Three kinds of knowledge | demo_only | Persist shared project solution notes separately from automatically active owner-feedback personal corrections; private direct/search/run-manifest checks, edit/disable/retire and replay suppression. | PC-10 |
| L3 · From repeated corrections to a skill | demo_only | Canonical-feedback dedupe and overlapping-skill search before draft; editable immutable skill draft/scope/base-digest review, declarative patch adoption, dismissal suppression and scoped supersession. | PC-10, PC-05 |
| L4 · Bounded context | missing | Bound task-trigger/project/identity guidance selection; dedupe/conflict resolution; pin exact learning versions/skill digests/context budget in manifest; never preload or expose private history. | PC-10, PC-07 |
| R4 · Review lifetime | missing | Independent revision preview leases/readiness/routes; maintain open review beyond run/browser lifetime, teardown per verdict, concurrent retained-version rechecks, capacity/loss recovery. | PC-09 |
| R5 · Compare and comment | demo_only | Persist paired revision/route/viewport screenshots and plain/element comments; cooperative picker validates origin/session/payload and no click-through; blocked-frame separate-tab fallback. | PC-09 |
| R6 · Supporting services trial | missing | Trial flake+devenv, standalone devenv and plain start entrypoints with isolated ports/data/dependencies, blocked production/mail, partial-failure cleanup and no duplicate service configuration. | PC-06, PC-09 |
| R1 · Issue workspace | partial_fixture | Populate Overview with real plan/criteria/dependencies and workspace tabs with integrated source diff, checks, authorized retained files, redacted provider events, interrupt/steering capability fallback. | PC-07, PC-08, PC-09 |
| R2 · Feed and storage | partial_fixture | Generalize verified multi-output retained storage/upload with pagination/history/producer/type/intermediate filters, safe media/downloads, retention expiry and preview relaunch inputs. Remove issue-to-one-artifact projection. | PC-08, PC-09 |
| R3 · Review commands | partial_fixture | Test multiple required deliverables, rejection/retry and immutable current-head conflicts; gate changed scope and separate new assignment from instant fake execution; complete blocking-request/children checks with policy decisions. | PC-02, PC-05, PC-07, PC-08 |
| S1 · Manage skills | demo_only | Versioned pinned bundle registry/import/diff/rollback with supporting files, scope/dependency/cycle/conflict validation, declarative patches, reviewed drafts and managed-run usage distinct from install. | PC-10 |
| S2 · Use skills from any terminal | missing | Enroll sync targets, validate Codex/Claude native discovery using synthetic bundles and temporary CLI homes, active global-only atomic cache/install/rollback/collision/offline status; never distribute private guidance. | PC-10, PC-14 |
| T1 · Project authority | partial_fixture | Authenticated actor/project policy versions and action-specific deny/ask/allow with immutable scope/target/expiry; revoke before dispatch, single decision and broker-only credentials; no review-as-authority. | PC-01, PC-05, PC-11 |
| T2 · Worker and preview boundaries | partial_fixture | Verified sandbox plus separate-origin authenticated preview gateway, issue-scoped traversal/symlink reads/redaction/quotas, native worker login references and coordinated DB/blob backup restore/reconcile. | PC-01, PC-06, PC-09, PC-14 |

## Immediate coherent product slices

1. **PC-02: usable manual planning.** A real new project, epic, root issue and two children survive restart and another browser. This can start immediately without Shorekeeper, registration, provider spend or changes to hosting. Follow with scope/dependency editing and server graph validation. Do not add a direct owner “create agent identity” shortcut.
2. **PC-01 → PC-03: authenticated genuine existing-Shorekeeper chat.** Authentication gates network exposure; contract discovery and local fake conformance do not wait for live access. Persist primary/dedicated threads and send/reply correlation; connect the existing installation without taking over its lifecycle. Require actual provider/adapter receipt, not a local echo. Preserve offline drafts/manual navigation.
3. **PC-04 → PC-05: genuine agent creation and authority.** Owner authors a definition; active coordinator creates the identity once. Preserve that identity/version/history, allow manual assignment of existing agents offline, then implement roster threshold, durable decisions/events/MCP/replay and direct peer messaging.
4. **PC-06 in parallel, then PC-07 → PC-08 → PC-09.** Prove actual-host execution isolation before enabling untrusted work, then real worker output, delegator-owned integration and independent exact-revision previews. Fixture green cannot substitute for these gates.

All remaining accepted features remain scheduled below, including learning/vault/skills, both forges, workflows, routines and portability/restore. Quota exhaustion on one harness changes only the worker allocation, never the acceptance target or credential boundary.

## Dependency graph and scheduling

The private ledger is machine-readable scheduling state. Every slice has explicit dependencies, exact existing/future paths, requirements/acceptance IDs, commands, gates and external blockers. Future paths are explicitly labeled; no such implementation files are created by this plan.

- Layer 1: PC-01, PC-02, PC-06.
- Layer 2: PC-03.
- Layer 3: PC-04.
- Layer 4: PC-05.
- Layer 5: PC-07, PC-10, PC-11.
- Layer 6: PC-08.
- Layer 7: PC-09, PC-12.
- Layer 8: PC-13.
- Layer 9: PC-14.

Layers are dependency structure, not an instruction to complete a broad refactor before delivering a small visible improvement. Initial local-ready slices are PC-01, PC-02 and PC-06. Prefer PC-02 for the first owner-visible change while PC-01/PC-03 discovery proceeds. External setup blocks live signoff, not deterministic implementation/conformance. A slice cannot be marked complete until all its gates and linked source clauses are evidenced; completed task lists alone are insufficient.

## Execution rules and reproducible commands

Run commands from the repository root. Enter `nix develop`; when flakes are disabled, use the README’s one-command experimental-feature flags rather than modifying global Nix configuration. Do not reinstall dependencies or reset the owner database just to run an audit. The existing isolated harnesses are the default verification environment.

```sh
python3 tools/check_docs.py
cargo test --locked
# This deliberately runs ignored database coverage on a fresh isolated cluster:
tools/test-db
npm --prefix apps/web run check
# Existing real local API fixture browser target, after required builds:
npm --prefix apps/web test -- --project api
# Full regression gate; run in development shell, with dependencies/browser present:
tools/check
```

Expected baseline: isolated PostgreSQL tests, four real-API fixture browser cases and the existing full regression suite stay green. New behavior tests must first fail for the missing behavior, not an unavailable executable or database. New tests are added to the existing harness or a new explicit isolated suite; update `tools/check` to include them. Never report planned test output as executed output.

**Leaf work discipline:** the numbered tasks below are coherent deliverable slices. Each step is broken into one 2–5 minute test/assertion, migration constraint, handler branch or UI binding at a time; substantial trials are not falsely estimated as five minutes. Follow RED → run/inspect RED → minimal implementation → GREEN/replay/restart → integrated regression. Do not prewrite full unknown external APIs. Discover their real contract first and add a local adapter conformance test. The normal writing-plans commit step is deliberately omitted: **no commits/pushes are authorized**.

### Immediate leaf queue (execute in order within its slice)

- PC-02.1: add a failing isolated DB/API test for creating one empty project and replaying its idempotency key; assert unique key/starting policy/actor and persisted read-back.
- PC-02.2: add the minimal project migration/service command and route, run that exact test, then bind New project in `DataSource`, HTTP adapter and `Editor.svelte`; browser reload/second-context test must use HTTP mode.
- PC-02.3: repeat RED/GREEN for epic creation and root issue assignment; test cross-project epic rejection and inherited child epic before enabling the control.
- PC-02.4: add material-scope editing and dependency graph tests separately; no cycle/cross-project mutation may leave a partially changed graph; retain reorder scope invariant.
- PC-03.1: inspect official current Hermes docs and installed adapter capabilities **without printing secrets**; record only non-secret transport/session/event shape and an opt-in connection prerequisite. No guessed endpoint or extra Hermes process.
- PC-03.2: add persistent primary/history/send correlation conformance using fake adapter; restart and second browser read the same messages. Then add transactional reset/branch/late-reply and stale-send tests individually.
- PC-03.3: bind persistent composer/history/branch/reset controls, then run one authorized genuine round-trip to the existing Shorekeeper with correlated adapter receipt; unavailable setup is an explicit live blocker, not a fabricated success.
- PC-04.1: add coordinator-generation-only identity creation and request dedupe tests; only after those pass wire owner definition request and temporary-to-saved promotion.

## Implementation tasks

### Task 1: PC-01 · Authenticated private access

**Objective:** Add authenticated owner and distinct service identities; keep loopback stub test-only. Resolve owner sign-in/private-origin choice before exposing data. Authenticated LAN/VPN control plane and separate preview origin only; reject unauthenticated/CSRF/cross-origin requests.

**Dependencies:** None; local synthetic work may start now. **Priority:** P0.

**Files:**
- Inspect/modify during implementation: `apps/server/src/api.rs`.
- Inspect/modify during implementation: `apps/server/src/main.rs`.
- Inspect/modify during implementation: `apps/web/src/lib/httpDataSource.ts`.
- Inspect/modify during implementation: `apps/server/src/tests.rs`.
- Inspect/modify during implementation: `tools/dev`.

**Step 1: Write a failing test.** Take the first unmet assertion below, add only that test in the isolated API/DB/browser harness and retain its source acceptance ID.

- An unauthenticated peer cannot read or mutate; owner session works; actor spoof denied; disabled identity/revocation effective.
- Non-loopback stub remains refused. Authorized LAN/VPN exposure requires separate owner-approved operational setup.

**Step 2: Run to verify failure.** Run the relevant isolated target (`tools/test-db` for DB/API invariants; `npm --prefix apps/web test -- --project api` for a new HTTP browser scenario). For worker/adapter/clock/sync tests, add and execute the explicit new deterministic target before advertising that capability. Record the actual failing assertion; commands or test names for unknown interfaces are not invented here.

**Step 3: Minimal implementation.** Implement that one assertion through the shared authenticated domain path and corresponding persistent UI. Inspect the listed files first. Add one migration/constraint or handler branch at a time; preserve existing dirty work. Keep synthetic and live provenance explicit. Repeat Steps 1–3 for each remaining gate rather than writing a speculative complete service.

**Step 4: Verify GREEN and integration.** Re-run the exact target and its negative/replay/stale/restart cases, then `tools/check`. Read back persisted state after writes and compare evidence on the same immutable target; process exit alone is insufficient. Attach actual command/result/artifact references to linked ledger clauses; no commit.

**Coverage:** T1, T2, H1; exact source unit and acceptance ID lists are in this slice’s JSON entry. **Live setup blockers:** OWNER-ACCESS

### Task 2: PC-02 · Persistent projects, epics and complete manual planning

**Objective:** Create real project and starting-policy command, epics and root issue assignment; versioned material scope edits and acyclic same-project dependencies. Connect forms in HTTP mode and retain manual existing-profile assignment while coordinator offline.

**Dependencies:** None; local synthetic work may start now. **Priority:** P0.

**Files:**
- Inspect/modify during implementation: `apps/server/src/commands.rs`.
- Inspect/modify during implementation: `apps/server/src/api.rs`.
- Inspect/modify during implementation: `apps/server/migrations/`.
- Inspect/modify during implementation: `apps/web/src/lib/dataSource.ts`.
- Inspect/modify during implementation: `apps/web/src/lib/httpDataSource.ts`.
- Inspect/modify during implementation: `apps/web/src/lib/Editor.svelte`.
- Inspect/modify during implementation: `apps/web/src/lib/Board.svelte`.
- Inspect/modify during implementation: `apps/web/src/lib/Directory.svelte`.
- Inspect/modify during implementation: `apps/server/src/tests.rs`.
- Inspect/modify during implementation: `apps/web/tests/slice1.spec.ts`.

**Step 1: Write a failing test.** Take the first unmet assertion below, add only that test in the isolated API/DB/browser harness and retain its source acceptance ID.

- Create project/epic/root/two children through browser, restart server and use second browser: all persist.
- Reject grandchild, cross-project parent/epic, dependency cycles and stale scopes; reordering never changes scope.

**Step 2: Run to verify failure.** Run the relevant isolated target (`tools/test-db` for DB/API invariants; `npm --prefix apps/web test -- --project api` for a new HTTP browser scenario). For worker/adapter/clock/sync tests, add and execute the explicit new deterministic target before advertising that capability. Record the actual failing assertion; commands or test names for unknown interfaces are not invented here.

**Step 3: Minimal implementation.** Implement that one assertion through the shared authenticated domain path and corresponding persistent UI. Inspect the listed files first. Add one migration/constraint or handler branch at a time; preserve existing dirty work. Keep synthetic and live provenance explicit. Repeat Steps 1–3 for each remaining gate rather than writing a speculative complete service.

**Step 4: Verify GREEN and integration.** Re-run the exact target and its negative/replay/stale/restart cases, then `tools/check`. Read back persisted state after writes and compare evidence on the same immutable target; process exit alone is insufficient. Attach actual command/result/artifact references to linked ledger clauses; no commit.

**Coverage:** B1, B2, R3; exact source unit and acceptance ID lists are in this slice’s JSON entry. **Live setup blockers:** None beyond prerequisite slices; any newly discovered unavailable capability must be recorded explicitly.

### Task 3: PC-03 · Real existing-Shorekeeper conversation

**Objective:** Discover the existing Hermes deployment supported session/adapter contract and current documentation before selecting an endpoint. Do not start a replacement Hermes or invent a chat API. Persist threads/messages/correlations/outbox with a fake adapter conformance test first, then connect a separate authenticated adapter to existing Shorekeeper.

**Dependencies:** PC-01 **Priority:** P0.

**Files:**
- Inspect/modify during implementation: `docs/contracts.md`.
- Inspect/modify during implementation: `docs/api.md`.
- Inspect/modify during implementation: `apps/server/src/api.rs`.
- Inspect/modify during implementation: `apps/server/migrations/`.
- Inspect/modify during implementation: `apps/server/src/`.
- Inspect/modify during implementation: `apps/web/src/lib/dataSource.ts`.
- Inspect/modify during implementation: `apps/web/src/lib/httpDataSource.ts`.
- Inspect/modify during implementation: `apps/web/src/lib/workspace.svelte.ts`.
- Inspect/modify during implementation: `apps/web/src/lib/Home.svelte`.
- Inspect/modify during implementation: `apps/web/tests/slice1.spec.ts`.

**Step 1: Write a failing test.** Take the first unmet assertion below, add only that test in the isolated API/DB/browser harness and retain its source acceptance ID.

- Two genuine replies across reload/second device use same primary; backend restart preserves messages. Save adapter/provider session receipt in private evidence, not just displayed text.
- Branch/reset replay/late reply tests pass; /new invokes no model and rotates provider session; page load invokes none.
- Disconnect adapter: queue or fail honestly and retain drafts; no canned echo labelled live.

**Step 2: Run to verify failure.** Run the relevant isolated target (`tools/test-db` for DB/API invariants; `npm --prefix apps/web test -- --project api` for a new HTTP browser scenario). For worker/adapter/clock/sync tests, add and execute the explicit new deterministic target before advertising that capability. Record the actual failing assertion; commands or test names for unknown interfaces are not invented here.

**Step 3: Minimal implementation.** Implement that one assertion through the shared authenticated domain path and corresponding persistent UI. Inspect the listed files first. Add one migration/constraint or handler branch at a time; preserve existing dirty work. Keep synthetic and live provenance explicit. Repeat Steps 1–3 for each remaining gate rather than writing a speculative complete service.

**Step 4: Verify GREEN and integration.** Re-run the exact target and its negative/replay/stale/restart cases, then `tools/check`. Read back persisted state after writes and compare evidence on the same immutable target; process exit alone is insufficient. Attach actual command/result/artifact references to linked ledger clauses; no commit.

**Coverage:** H1, H4, E1; exact source unit and acceptance ID lists are in this slice’s JSON entry. **Live setup blockers:** OWNER-SHOREKEEPER

### Task 4: PC-04 · Coordinator-created identities and versioned definitions

**Objective:** Allow owner to author profile definitions and request creation; only current authenticated coordinator generation creates identity, including temporary. Persist immutable versions, stable actor/avatar/history, promotion/export and existing-agent manual assignment.

**Dependencies:** PC-01, PC-03 **Priority:** P0.

**Files:**
- Inspect/modify during implementation: `apps/server/migrations/`.
- Inspect/modify during implementation: `apps/server/src/commands.rs`.
- Inspect/modify during implementation: `apps/server/src/api.rs`.
- Inspect/modify during implementation: `apps/server/src/tests.rs`.
- Inspect/modify during implementation: `apps/web/src/lib/dataSource.ts`.
- Inspect/modify during implementation: `apps/web/src/lib/httpDataSource.ts`.
- Inspect/modify during implementation: `apps/web/src/lib/Directory.svelte`.
- Inspect/modify during implementation: `apps/web/src/lib/Editor.svelte`.

**Step 1: Write a failing test.** Take the first unmet assertion below, add only that test in the isolated API/DB/browser harness and retain its source acceptance ID.

- Owner definition request round-trips through actual active coordinator and yields one persistent specialist; duplicate delivery yields same identity.
- Lead, peer, owner direct identity-create and replaced coordinator denied; offline coordinator request stays pending while existing manual agent use works.

**Step 2: Run to verify failure.** Run the relevant isolated target (`tools/test-db` for DB/API invariants; `npm --prefix apps/web test -- --project api` for a new HTTP browser scenario). For worker/adapter/clock/sync tests, add and execute the explicit new deterministic target before advertising that capability. Record the actual failing assertion; commands or test names for unknown interfaces are not invented here.

**Step 3: Minimal implementation.** Implement that one assertion through the shared authenticated domain path and corresponding persistent UI. Inspect the listed files first. Add one migration/constraint or handler branch at a time; preserve existing dirty work. Keep synthetic and live provenance explicit. Repeat Steps 1–3 for each remaining gate rather than writing a speculative complete service.

**Step 4: Verify GREEN and integration.** Re-run the exact target and its negative/replay/stale/restart cases, then `tools/check`. Read back persisted state after writes and compare evidence on the same immutable target; process exit alone is insufficient. Attach actual command/result/artifact references to linked ledger clauses; no commit.

**Coverage:** E2, E5, L1; exact source unit and acceptance ID lists are in this slice’s JSON entry. **Live setup blockers:** None beyond prerequisite slices; any newly discovered unavailable capability must be recorded explicitly.

### Task 5: PC-05 · Authority, durable events, inbox and delegation

**Objective:** Centralize shared actor-aware command checks; versioned scope/policy/exact-target decisions, outbox/replay/snapshots and MCP bridge. Enforce one active coordinator generation, two-member roster threshold, peer-message ACLs and single authoritative optional Discord decision.

**Dependencies:** PC-01, PC-03, PC-04 **Priority:** P1.

**Files:**
- Inspect/modify during implementation: `apps/server/src/commands.rs`.
- Inspect/modify during implementation: `apps/server/src/api.rs`.
- Inspect/modify during implementation: `apps/server/migrations/`.
- Inspect/modify during implementation: `apps/server/src/tests.rs`.
- Inspect/modify during implementation: `apps/web/src/lib/Decisions.svelte`.
- Inspect/modify during implementation: `apps/web/src/lib/App.svelte`.
- Inspect/modify during implementation: `apps/web/src/lib/workspace.svelte.ts`.
- Inspect/modify during implementation: `docs/contracts.md`.

**Step 1: Write a failing test.** Take the first unmet assertion below, add only that test in the isolated API/DB/browser harness and retain its source acceptance ID.

- Approve twice across authenticated surfaces: one grant/assignment; changed scope/target/expiry/revocation denies dispatch.
- One member denies/two allow/out-of-roster denies/remove-before-dispatch holds; replaced coordinator credentials fenced.
- Peer question retry stays one thread; message grants no assignment/run/public action; revoked reader sees no text/attachments.
- Reconnect replay cannot miss concurrent commits; replacement coordinator recovers durable state without private transcript.

**Step 2: Run to verify failure.** Run the relevant isolated target (`tools/test-db` for DB/API invariants; `npm --prefix apps/web test -- --project api` for a new HTTP browser scenario). For worker/adapter/clock/sync tests, add and execute the explicit new deterministic target before advertising that capability. Record the actual failing assertion; commands or test names for unknown interfaces are not invented here.

**Step 3: Minimal implementation.** Implement that one assertion through the shared authenticated domain path and corresponding persistent UI. Inspect the listed files first. Add one migration/constraint or handler branch at a time; preserve existing dirty work. Keep synthetic and live provenance explicit. Repeat Steps 1–3 for each remaining gate rather than writing a speculative complete service.

**Step 4: Verify GREEN and integration.** Re-run the exact target and its negative/replay/stale/restart cases, then `tools/check`. Read back persisted state after writes and compare evidence on the same immutable target; process exit alone is insufficient. Attach actual command/result/artifact references to linked ledger clauses; no commit.

**Coverage:** T1, E1, E5, E6, B4, H3; exact source unit and acceptance ID lists are in this slice’s JSON entry. **Live setup blockers:** None beyond prerequisite slices; any newly discovered unavailable capability must be recorded explicitly.

### Task 6: PC-06 · Actual-host project-shell isolation trial

**Objective:** Run all ENVIRONMENTS-TRIAL cases with synthetic projects/dummy credentials on actual worker. Compare Nixpak stable launcher and direct Bubblewrap with identical tests. Record decision evidence; if neither confines file/Git/shell/runtime paths, retain trusted-fixture-only and propose VM, no automatic host policy weakening.

**Dependencies:** None; local synthetic work may start now. **Priority:** P1.

**Files:**
- Inspect/modify during implementation: `docs/specs/environments.md`.
- Inspect/modify during implementation: `docs/adr/0014-project-shells.md`.
- Inspect/modify during implementation: `docs/adr/0017-preview-services.md`.
- Create after contract/trial discovery: `apps/worker/ (proposed)`.
- Create after contract/trial discovery: `tools/ (new trial harness)`.

**Step 1: Write a failing test.** Take the first unmet assertion below, add only that test in the isolated API/DB/browser harness and retain its source acceptance ID.

- Two named/default shells and hooks confined; dummy host secrets/other checkout/SSH/daemon/socket/host network fail; resource and process cleanup proven.
- Record real kernel/namespaces/version/cold-warm time/disk; no provider credentials mounted in task. Proposed ADRs remain proposed unless owner resolves them.

**Step 2: Run to verify failure.** Run the relevant isolated target (`tools/test-db` for DB/API invariants; `npm --prefix apps/web test -- --project api` for a new HTTP browser scenario). For worker/adapter/clock/sync tests, add and execute the explicit new deterministic target before advertising that capability. Record the actual failing assertion; commands or test names for unknown interfaces are not invented here.

**Step 3: Minimal implementation.** Implement that one assertion through the shared authenticated domain path and corresponding persistent UI. Inspect the listed files first. Add one migration/constraint or handler branch at a time; preserve existing dirty work. Keep synthetic and live provenance explicit. Repeat Steps 1–3 for each remaining gate rather than writing a speculative complete service.

**Step 4: Verify GREEN and integration.** Re-run the exact target and its negative/replay/stale/restart cases, then `tools/check`. Read back persisted state after writes and compare evidence on the same immutable target; process exit alone is insufficient. Attach actual command/result/artifact references to linked ledger clauses; no commit.

**Coverage:** E7, E8, E9, T2, R6; exact source unit and acceptance ID lists are in this slice’s JSON entry. **Live setup blockers:** OWNER-WORKER

### Task 7: PC-07 · Real leased worker and runtime execution

**Objective:** Add separate outbound worker and protocol only when needed; eligible queue/manifest/current epoch heartbeat, lost/stop/retry reconcile, capabilities and capacity. Fake first, then opt-in Codex and local Ollama per roadmap; Claude/agy or other installed authenticated adapters stay native and isolated. Run actual task commands, not fixture mutation.

**Dependencies:** PC-02, PC-04, PC-05, PC-06 **Priority:** P1.

**Files:**
- Create after contract/trial discovery: `apps/worker/ (proposed)`.
- Create after contract/trial discovery: `crates/protocol/ (only when second executable exists)`.
- Inspect/modify during implementation: `apps/server/src/`.
- Inspect/modify during implementation: `apps/server/migrations/`.
- Inspect/modify during implementation: `apps/web/src/lib/Review.svelte`.
- Inspect/modify during implementation: `apps/web/src/lib/workspace.svelte.ts`.
- Inspect/modify during implementation: `tools/test-db`.

**Step 1: Write a failing test.** Take the first unmet assertion below, add only that test in the isolated API/DB/browser harness and retain its source acceptance ID.

- Close browser and stop coordinator: authorized work finishes. Kill worker after upload; reconcile one output, reject old epoch, prevent duplicate publish.
- Stop fences whole process group/side effects; retry bounded; missing capability/local-only/cloud/wake/budget fail closed with reason.
- Pin skill/environment/scope/policy manifests; explicitly test real vs fake adapter origin.

**Step 2: Run to verify failure.** Run the relevant isolated target (`tools/test-db` for DB/API invariants; `npm --prefix apps/web test -- --project api` for a new HTTP browser scenario). For worker/adapter/clock/sync tests, add and execute the explicit new deterministic target before advertising that capability. Record the actual failing assertion; commands or test names for unknown interfaces are not invented here.

**Step 3: Minimal implementation.** Implement that one assertion through the shared authenticated domain path and corresponding persistent UI. Inspect the listed files first. Add one migration/constraint or handler branch at a time; preserve existing dirty work. Keep synthetic and live provenance explicit. Repeat Steps 1–3 for each remaining gate rather than writing a speculative complete service.

**Step 4: Verify GREEN and integration.** Re-run the exact target and its negative/replay/stale/restart cases, then `tools/check`. Read back persisted state after writes and compare evidence on the same immutable target; process exit alone is insufficient. Attach actual command/result/artifact references to linked ledger clauses; no commit.

**Coverage:** E2, E3, E4, E7, E10, R1, B2; exact source unit and acceptance ID lists are in this slice’s JSON entry. **Live setup blockers:** None beyond prerequisite slices; any newly discovered unavailable capability must be recorded explicitly.

### Task 8: PC-08 · Integrated handoff and durable general artifacts

**Objective:** Seal independent child worktrees/snapshots with base/result/checks, transfer to original delegator, recover assembly checkpoint and require combined validation. Implement staged byte verification, general retained multi-output manifests/media/files/downloads and source/check evidence; preserve app and no-Git report flows.

**Dependencies:** PC-07 **Priority:** P1.

**Files:**
- Inspect/modify during implementation: `apps/server/src/commands.rs`.
- Inspect/modify during implementation: `apps/server/src/api.rs`.
- Inspect/modify during implementation: `apps/server/migrations/`.
- Inspect/modify during implementation: `apps/worker/`.
- Inspect/modify during implementation: `apps/web/src/lib/httpDataSource.ts`.
- Inspect/modify during implementation: `apps/web/src/lib/Review.svelte`.
- Inspect/modify during implementation: `apps/web/src/lib/Evidence.svelte`.
- Inspect/modify during implementation: `apps/web/src/lib/Gallery.svelte`.
- Inspect/modify during implementation: `apps/web/tests/slice1.spec.ts`.

**Step 1: Write a failing test.** Take the first unmet assertion below, add only that test in the isolated API/DB/browser harness and retain its source acceptance ID.

- Overlapping writers isolated/read-only reviewer cannot edit; child tests pass but combined failure blocks review; restart assembly does not reapply.
- Two required outputs: accept one leaves other pending, no completion or external action. Delete workspace: retained verified files remain; missing bytes/expired refs honest.
- Real small app improvement v1→feedback→v2 and fixture-document report work without fake Git metadata.

**Step 2: Run to verify failure.** Run the relevant isolated target (`tools/test-db` for DB/API invariants; `npm --prefix apps/web test -- --project api` for a new HTTP browser scenario). For worker/adapter/clock/sync tests, add and execute the explicit new deterministic target before advertising that capability. Record the actual failing assertion; commands or test names for unknown interfaces are not invented here.

**Step 3: Minimal implementation.** Implement that one assertion through the shared authenticated domain path and corresponding persistent UI. Inspect the listed files first. Add one migration/constraint or handler branch at a time; preserve existing dirty work. Keep synthetic and live provenance explicit. Repeat Steps 1–3 for each remaining gate rather than writing a speculative complete service.

**Step 4: Verify GREEN and integration.** Re-run the exact target and its negative/replay/stale/restart cases, then `tools/check`. Read back persisted state after writes and compare evidence on the same immutable target; process exit alone is insufficient. Attach actual command/result/artifact references to linked ledger clauses; no commit.

**Coverage:** E10, R1, R2, R3; exact source unit and acceptance ID lists are in this slice’s JSON entry. **Live setup blockers:** None beyond prerequisite slices; any newly discovered unavailable capability must be recorded explicitly.

### Task 9: PC-09 · Independent previews, rechecks and review evidence

**Objective:** Separate-origin authenticated gateway and independent preview leases/readiness for exact retained revisions. Integrate selected start recipe; trial optional devenv variants. Persist screenshots and cooperative element anchors, plain-comment/separate-tab fallback, capacity/expiry and complete dependency teardown.

**Dependencies:** PC-06, PC-08 **Priority:** P1.

**Files:**
- Inspect/modify during implementation: `apps/worker/`.
- Inspect/modify during implementation: `apps/server/src/`.
- Inspect/modify during implementation: `apps/server/migrations/`.
- Inspect/modify during implementation: `apps/web/src/lib/Review.svelte`.
- Inspect/modify during implementation: `apps/web/src/lib/Evidence.svelte`.
- Inspect/modify during implementation: `apps/web/tests/slice1.spec.ts`.

**Step 1: Write a failing test.** Take the first unmet assertion below, add only that test in the isolated API/DB/browser harness and retain its source acceptance ID.

- Browser/agent exit keeps review app alive; end review stops app/dependencies/routes but not issue; old revision recheck never swaps latest.
- v1/v2 isolated services/test data coexist and teardown independently; stale route/worker fails closed.
- Saved screenshots compare after shutdown; v1 anchor stays v1; invalid postMessage/framing policy cannot leak credentials.

**Step 2: Run to verify failure.** Run the relevant isolated target (`tools/test-db` for DB/API invariants; `npm --prefix apps/web test -- --project api` for a new HTTP browser scenario). For worker/adapter/clock/sync tests, add and execute the explicit new deterministic target before advertising that capability. Record the actual failing assertion; commands or test names for unknown interfaces are not invented here.

**Step 3: Minimal implementation.** Implement that one assertion through the shared authenticated domain path and corresponding persistent UI. Inspect the listed files first. Add one migration/constraint or handler branch at a time; preserve existing dirty work. Keep synthetic and live provenance explicit. Repeat Steps 1–3 for each remaining gate rather than writing a speculative complete service.

**Step 4: Verify GREEN and integration.** Re-run the exact target and its negative/replay/stale/restart cases, then `tools/check`. Read back persisted state after writes and compare evidence on the same immutable target; process exit alone is insufficient. Attach actual command/result/artifact references to linked ledger clauses; no commit.

**Coverage:** R4, R5, R6, T2; exact source unit and acceptance ID lists are in this slice’s JSON entry. **Live setup blockers:** None beyond prerequisite slices; any newly discovered unavailable capability must be recorded explicitly.

### Task 10: PC-10 · Knowledge, private learning and reviewed skill registry

**Objective:** Deliver filesystem-authoritative vault and ACL-first literal search/edits/history/clarifications; durable shared experience vs automatic private owner-feedback corrections; bounded pinned context; canonical dedupe skill drafts/exact review and dependency-aware pinned bundle registry. Test native global-only CLI distribution using temporary homes/synthetic bundles before enrolled hosts.

**Dependencies:** PC-04, PC-05 **Priority:** P1.

**Files:**
- Inspect/modify during implementation: `apps/server/src/`.
- Inspect/modify during implementation: `apps/server/migrations/`.
- Inspect/modify during implementation: `apps/worker/`.
- Inspect/modify during implementation: `apps/web/src/lib/Directory.svelte`.
- Inspect/modify during implementation: `apps/web/src/lib/Decisions.svelte`.
- Inspect/modify during implementation: `apps/web/src/lib/Review.svelte`.
- Inspect/modify during implementation: `examples/vault/`.
- Create after contract/trial discovery: `tools/ (new isolated CLI conformance)`.

**Step 1: Write a failing test.** Take the first unmet assertion below, add only that test in the isolated API/DB/browser harness and retain its source acceptance ID.

- Project→literal alias→inbox fallback returns path/line/digest and one clarification; conflict/symlink/counts/backlinks do not leak.
- Automatic correction requires zero approvals; disabled replay stays disabled; peer can read solution not private correction/direct-ID/manifest.
- One editable draft across canonical feedback; stale approval rejected; declarative change waits adoption. Before/after runs show only applicable pinned approved guidance.
- Pinned import missing dependency/cycle conflicts, atomic offline install/rollback/local edit preservation and no private/draft export.

**Step 2: Run to verify failure.** Run the relevant isolated target (`tools/test-db` for DB/API invariants; `npm --prefix apps/web test -- --project api` for a new HTTP browser scenario). For worker/adapter/clock/sync tests, add and execute the explicit new deterministic target before advertising that capability. Record the actual failing assertion; commands or test names for unknown interfaces are not invented here.

**Step 3: Minimal implementation.** Implement that one assertion through the shared authenticated domain path and corresponding persistent UI. Inspect the listed files first. Add one migration/constraint or handler branch at a time; preserve existing dirty work. Keep synthetic and live provenance explicit. Repeat Steps 1–3 for each remaining gate rather than writing a speculative complete service.

**Step 4: Verify GREEN and integration.** Re-run the exact target and its negative/replay/stale/restart cases, then `tools/check`. Read back persisted state after writes and compare evidence on the same immutable target; process exit alone is insufficient. Attach actual command/result/artifact references to linked ledger clauses; no commit.

**Coverage:** K1, K2, K3, K4, L1, L2, L3, L4, S1, S2; exact source unit and acceptance ID lists are in this slice’s JSON entry. **Live setup blockers:** None beyond prerequisite slices; any newly discovered unavailable capability must be recorded explicitly.

### Task 11: PC-11 · Forge setup templates and trusted credential broker

**Objective:** Implement redacted binding metadata/verification/revoke and typed broker with isolated gh/glab/Git transport identity. Provide real GitHub/GitLab setup templates/checklist if owner application registration is required; no invented IDs, secrets, callback hosts or tokens. Offline fake conformance first.

**Dependencies:** PC-01, PC-05 **Priority:** P1.

**Files:**
- Inspect/modify during implementation: `apps/server/src/`.
- Inspect/modify during implementation: `apps/server/migrations/`.
- Inspect/modify during implementation: `apps/web/src/lib/Directory.svelte`.
- Create after contract/trial discovery: `docs/ (new setup templates by future implementer)`.
- Inspect/modify during implementation: `apps/server/src/tests.rs`.

**Step 1: Write a failing test.** Take the first unmet assertion below, add only that test in the isolated API/DB/browser harness and retain its source acceptance ID.

- Unexpected/missing/expired/revoked binding blocks with no fallback; configured account/Git identity shown; secret never enters task/log/prompt/API.
- Template enumerates actual selected integration mode required permissions/webhook secret reference/callback verification/owner steps and remains external-setup-blocked until verified.

**Step 2: Run to verify failure.** Run the relevant isolated target (`tools/test-db` for DB/API invariants; `npm --prefix apps/web test -- --project api` for a new HTTP browser scenario). For worker/adapter/clock/sync tests, add and execute the explicit new deterministic target before advertising that capability. Record the actual failing assertion; commands or test names for unknown interfaces are not invented here.

**Step 3: Minimal implementation.** Implement that one assertion through the shared authenticated domain path and corresponding persistent UI. Inspect the listed files first. Add one migration/constraint or handler branch at a time; preserve existing dirty work. Keep synthetic and live provenance explicit. Repeat Steps 1–3 for each remaining gate rather than writing a speculative complete service.

**Step 4: Verify GREEN and integration.** Re-run the exact target and its negative/replay/stale/restart cases, then `tools/check`. Read back persisted state after writes and compare evidence on the same immutable target; process exit alone is insufficient. Attach actual command/result/artifact references to linked ledger clauses; no commit.

**Coverage:** F1, F2, B3, T1; exact source unit and acceptance ID lists are in this slice’s JSON entry. **Live setup blockers:** OWNER-FORGE-SETUP

### Task 12: PC-12 · Both forges, attribution and exact-target workflows

**Objective:** Implement common conformance fake then GitHub and GitLab selective intake/reconcile and public visibility; internal contribution maps through squash. Versioned workflow/issue restrictive override, independent same-head review/CI/accept and conditional actions with receipts/uncertain-state reconcile.

**Dependencies:** PC-02, PC-08, PC-11 **Priority:** P2.

**Files:**
- Inspect/modify during implementation: `apps/server/src/`.
- Inspect/modify during implementation: `apps/server/migrations/`.
- Inspect/modify during implementation: `apps/web/src/lib/Board.svelte`.
- Inspect/modify during implementation: `apps/web/src/lib/Directory.svelte`.
- Inspect/modify during implementation: `apps/web/src/lib/Decisions.svelte`.
- Inspect/modify during implementation: `apps/server/src/tests.rs`.

**Step 1: Write a failing test.** Take the first unmet assertion below, add only that test in the isolated API/DB/browser harness and retain its source acceptance ID.

- Assignment twice/delayed edit→one card; personal intake-off/unrelated/unauthorized mention→none; upstream stop/change surfaces review.
- Two agents one account retain contribution attribution after squash; forged trailer grants no identity.
- Acceptance/CI either order and repeats→one exact-target action; new head/revocation/failing smoke→no stale merge/prod. Lost provider response reconciles before retry.
- No real remote writes in this authorization scope; opt-in owner-selected test repository actions need separate approval.

**Step 2: Run to verify failure.** Run the relevant isolated target (`tools/test-db` for DB/API invariants; `npm --prefix apps/web test -- --project api` for a new HTTP browser scenario). For worker/adapter/clock/sync tests, add and execute the explicit new deterministic target before advertising that capability. Record the actual failing assertion; commands or test names for unknown interfaces are not invented here.

**Step 3: Minimal implementation.** Implement that one assertion through the shared authenticated domain path and corresponding persistent UI. Inspect the listed files first. Add one migration/constraint or handler branch at a time; preserve existing dirty work. Keep synthetic and live provenance explicit. Repeat Steps 1–3 for each remaining gate rather than writing a speculative complete service.

**Step 4: Verify GREEN and integration.** Re-run the exact target and its negative/replay/stale/restart cases, then `tools/check`. Read back persisted state after writes and compare evidence on the same immutable target; process exit alone is insufficient. Attach actual command/result/artifact references to linked ledger clauses; no commit.

**Coverage:** B3, F1, F2, F3, T1; exact source unit and acceptance ID lists are in this slice’s JSON entry. **Live setup blockers:** OWNER-FORGE-SETUP, OWNER-REMOTE-WRITES

### Task 13: PC-13 · Durable personal routines and verified triggers

**Objective:** Versioned prompt routine with interpreted triggers/rules, fake clock then durable schedule/DST/event/manual occurrence/step claims/outbox/history and pause/stop. Use artifact/inbox/workflow services and retain definition through offline coordinator; prevent self-trigger recursion.

**Dependencies:** PC-03, PC-05, PC-10, PC-12 **Priority:** P2.

**Files:**
- Inspect/modify during implementation: `apps/server/src/`.
- Inspect/modify during implementation: `apps/server/migrations/`.
- Inspect/modify during implementation: `apps/web/src/lib/Directory.svelte`.
- Inspect/modify during implementation: `apps/web/src/lib/Home.svelte`.
- Inspect/modify during implementation: `apps/web/src/lib/Decisions.svelte`.
- Inspect/modify during implementation: `apps/server/src/tests.rs`.

**Step 1: Write a failing test.** Take the first unmet assertion below, add only that test in the isolated API/DB/browser harness and retain its source acceptance ID.

- Manual two deliberate runs/replay once, DST Sunday slot/restart→one sourced fixture report, CI event replay→one linked investigation.
- Definition edit/offline queue pins old version while current revoked authority stops execution; paused/missed/overlap defaults explicit.
- Changed release draft invalidates decision; no configured workflow means draft only.

**Step 2: Run to verify failure.** Run the relevant isolated target (`tools/test-db` for DB/API invariants; `npm --prefix apps/web test -- --project api` for a new HTTP browser scenario). For worker/adapter/clock/sync tests, add and execute the explicit new deterministic target before advertising that capability. Record the actual failing assertion; commands or test names for unknown interfaces are not invented here.

**Step 3: Minimal implementation.** Implement that one assertion through the shared authenticated domain path and corresponding persistent UI. Inspect the listed files first. Add one migration/constraint or handler branch at a time; preserve existing dirty work. Keep synthetic and live provenance explicit. Repeat Steps 1–3 for each remaining gate rather than writing a speculative complete service.

**Step 4: Verify GREEN and integration.** Re-run the exact target and its negative/replay/stale/restart cases, then `tools/check`. Read back persisted state after writes and compare evidence on the same immutable target; process exit alone is insufficient. Attach actual command/result/artifact references to linked ledger clauses; no commit.

**Coverage:** A1, A2, A3; exact source unit and acceptance ID lists are in this slice’s JSON entry. **Live setup blockers:** None beyond prerequisite slices; any newly discovered unavailable capability must be recorded explicitly.

### Task 14: PC-14 · Portable operation, restore and whole-journey acceptance

**Objective:** Package server/worker separately, Ubuntu systemd examples/NixOS module, secret references/limits, approved desktop enrollment/wake, consistent database+file backup and restore, opt-in adapter compatibility. Validate complete app on authenticated LAN/VPN from second device, coordinator disabled/replaced and restart/recovery.

**Dependencies:** PC-07, PC-09, PC-10, PC-12, PC-13 **Priority:** P2.

**Files:**
- Inspect/modify during implementation: `flake.nix`.
- Inspect/modify during implementation: `tools/`.
- Inspect/modify during implementation: `docs/ (future operating guide)`.
- Inspect/modify during implementation: `apps/server/src/`.
- Inspect/modify during implementation: `apps/worker/`.
- Inspect/modify during implementation: `apps/web/tests/`.

**Step 1: Write a failing test.** Take the first unmet assertion below, add only that test in the isolated API/DB/browser harness and retain its source acceptance ID.

- Restore onto fresh installation verifies file digests, decisions, threads/revisions/pending work and reconciles uncertain actions before dispatch; no remote wake/action replay.
- Finish both product journeys from user-created project to actual result/feedback/compare/accept/separate completion on another computer; every ledger clause signed off or explicitly blocked/proposed/deferred.

**Step 2: Run to verify failure.** Run the relevant isolated target (`tools/test-db` for DB/API invariants; `npm --prefix apps/web test -- --project api` for a new HTTP browser scenario). For worker/adapter/clock/sync tests, add and execute the explicit new deterministic target before advertising that capability. Record the actual failing assertion; commands or test names for unknown interfaces are not invented here.

**Step 3: Minimal implementation.** Implement that one assertion through the shared authenticated domain path and corresponding persistent UI. Inspect the listed files first. Add one migration/constraint or handler branch at a time; preserve existing dirty work. Keep synthetic and live provenance explicit. Repeat Steps 1–3 for each remaining gate rather than writing a speculative complete service.

**Step 4: Verify GREEN and integration.** Re-run the exact target and its negative/replay/stale/restart cases, then `tools/check`. Read back persisted state after writes and compare evidence on the same immutable target; process exit alone is insufficient. Attach actual command/result/artifact references to linked ledger clauses; no commit.

**Coverage:** T2, S2, E3, E1, R1; exact source unit and acceptance ID lists are in this slice’s JSON entry. **Live setup blockers:** OWNER-ACCESS, OWNER-WAKE, OWNER-DEPLOY

## External owner-setup blockers (not implementation excuses)

Never put a token, private prompt, account credential or machine-local installation path into tracked documentation. The private ledger may carry local paths, redacted receipts and setup state; store secret references only. If information is discoverable in non-secret local metadata or official docs, discover it before asking the owner. Never request credentials in chat.

| Blocker | Concrete owner/operator action | What may proceed without it |
| --- | --- | --- |
| OWNER-ACCESS | Confirm private LAN/VPN path, browser authentication and separate preview origin/credentials. Build/test all code locally first; do not rebind owner stub. | Session/domain tests and private-access examples; no hosting change. |
| OWNER-SHOREKEEPER | Discover actual installed Hermes version and supported authenticated session/event/MCP interface from official docs/local configuration metadata without reading or exporting tokens. Reuse existing installation, no lifecycle takeover. Ask only for unavailable endpoint/access authorization, never secret in chat. | Discover metadata/docs, fake conversation adapter, persistent thread/UI tests. |
| OWNER-WORKER | Authorize synthetic actual-host sandbox trials; record kernel/user-namespace restrictions and fail closed. No weakening policy, no task-accessible subscription login. | Synthetic harness/fixture preparation; keep untrusted execution disabled. |
| OWNER-FORGE-SETUP | Select integration mode/account/host/repository, register app/webhook if required, grant minimum scopes and provision secret reference in broker. Deliver actual setup templates now; no fabricated callback/app IDs or credential copying. | GitHub/GitLab setup templates and fake broker/intake conformance. |
| OWNER-REMOTE-WRITES | Separate explicit approval for real test-repository push/PR/merge/publish/deploy. Current task permits none; deterministic fake conformance is not blocked. | All deterministic delivery/idempotency/reconciliation tests. |
| OWNER-WAKE | Explicit desktop enrollment and per-wake authority; do not wake any host as acceptance shortcut. | Fake wake approval and offline-worker tests. |
| OWNER-DEPLOY | Review deployment/systemd/NixOS/private access and coordinated backup destination before installing services/changing hosting. Templates/local restore fixtures can proceed without deployment. | Build packaging/templates and disposable local backup/restore test. |

GitHub/GitLab registration may genuinely require external owner setup. Deliver usable setup templates selecting the real integration mode, minimum permissions, callback/webhook verification and secret-reference provisioning; do not mark either forge delivered until conformance and configured setup are verified. No fake live success or blank placeholder service qualifies. Runtime-native subscription login stays with its native authenticated adapter; direct API billing and paid fallback remain opt-in with budget authority.

## Definition of genuinely usable / final verification

- From a second computer through authenticated LAN/VPN, create project/epic/issue, state criteria, discuss with the actual existing Shorekeeper, request the coordinator to create a specialist and manually assign an existing one while it is offline. No terminal session, forwarding messages to oneself or browser-kept-alive dependency.
- Execute the documented small-app journey on a real tested worker: pinned base, close browser, return to integrated diff/files/checks/working preview, ask for narrower sidebar, compare exact v1/v2 and feedback, accept without implicit completion/external authority, explicitly complete. Publication follows a separately configured exact-target policy.
- Repeat with a report from a fixture document and no repository/branch/PR/preview requirements; multiple deliverables have independent current revisions/reviews.
- Exercise all 61 acceptance/trial IDs, every feature clause, draft-model invariant and relevant command contract through persistent services. Preserve authenticated actor checks, retry/idempotency, stale scope/target/lease, permission revocation and interrupted/recovered work. Keep actual-host boundary evidence distinct from fake CI proof.
- Verify coordinator handover, runtime capability/privacy/budget/wake limits, delegated combined validation, preview lifecycle, learning privacy, literal vault lookup/maintenance, reviewed skill publishing/offline native CLI distribution, both forge adapters/workflows, routine DST/replay and fresh-install backup/restore.
- For every ledger row, attach concrete code and executed test evidence or retain the concrete TODO/dependency/external owner-setup blocker. Explicitly deferred product boundaries remain deferred. A blocked or proposed item is not completed; no final “all goals done” claim while accepted requirements remain unverified. Do not weaken source requirements to fit implementation.

## Durable validation and resumption

The JSON is ignored private task state, not a public generated-data dependency. This plan remains portable and documents the required IDs/counts if that ledger must be rebuilt. Run the following **read-only** validator from the repository root; it detects source drift, verifies ADR status/register parity and inventory, validates all references and dependency cycles, and lists next-ready local slices. It does not execute services or approve external setup.

```sh
python3 - <<'PY'
from pathlib import Path
import collections, hashlib, json, re
root = Path.cwd()
p = root / ".local/delivery/requirements.json"
assert p.is_file(), "Private ledger absent: reconstruct inventory before signoff"
d = json.loads(p.read_text())
adr_paths = sorted((root / "docs/adr").glob("[0-9]*.md"))
spec_paths = sorted((root / "docs/specs").glob("*.md"))
assert len(adr_paths) == d["counts"]["numbered_adrs"]
assert len(spec_paths) == d["counts"]["spec_files"]
actual_features = set()
acceptance_count = 0
trial_count = 0
for p in spec_paths:
    text = p.read_text()
    ids = re.findall(r"^## ([A-Z]\d+) ·", text, re.M)
    assert len(ids) == len(set(ids))
    actual_features.update(ids)
    if "## Acceptance\n" in text:
        acceptance_count += len(re.findall(r"^- ", text.split("## Acceptance\n", 1)[1], re.M))
    if p.name == "environments.md":
        trial_count += len(re.findall(r"^- ", text.split("## E9 ·", 1)[1].split("## References", 1)[0], re.M))
assert actual_features == {f["id"] for f in d["features"]}
assert acceptance_count == d["counts"]["acceptance_bullets"]
assert trial_count == d["counts"]["environment_trial_cases"]
assert len(d["acceptance_scenarios"]) == acceptance_count + trial_count
register = (root / "docs/adr/README.md").read_text()
statuses = collections.Counter()
for a in d["adrs"]:
    path = root / a["path"]
    status = re.search(r"^Status: (Accepted|Proposed|Superseded)$", path.read_text(), re.M)[1]
    assert status == a["decision_status"]
    assert f"]({path.name}) | {status} |" in register
    statuses[status] += 1
assert statuses["Accepted"] == d["counts"]["accepted_adrs"]
assert statuses["Proposed"] == d["counts"]["proposed_adrs"]
for src in d["source_inventory"] + d["implementation_inventory"]:
    assert hashlib.sha256((root / src["path"]).read_bytes()).hexdigest() == src["sha256"], "Snapshot drift: " + src["path"]
for evidence in d["evidence"].values():
    lines = (root / evidence["path"]).read_text().splitlines()
    assert evidence["anchor"] in lines[evidence["line"] - 1], "Stale evidence anchor: " + evidence["path"]
for key in ("requirements", "features", "acceptance_scenarios", "logical_entities", "contract_operations"):
    records = d[key]
    assert len({r["id"] for r in records}) == len(records)
    for r in records:
        assert r["todo"].strip()
        assert all(e in d["evidence"] for e in r["evidence_ids"])
assert len(d["requirements"]) == d["counts"]["source_units"]
assert len(d["logical_entities"]) == d["counts"]["logical_entities"]
assert len(d["contract_operations"]) == d["counts"]["contract_rows"]
assert sum(len(c["operations"]) for c in d["contract_operations"]) == d["counts"]["named_contract_operations"]
slices = {s["id"]: s for s in d["dependency_plan"]["slices"]}
for key in ("requirements", "features", "acceptance_scenarios", "logical_entities", "contract_operations"):
    assert all(set(r["slice_ids"]) <= slices.keys() for r in d[key])
for s in slices.values():
    assert set(s["depends_on"]) <= slices.keys()
    assert all(b in {b["id"] for b in d["external_owner_setup"]} for b in s["external_blockers"])
done = set()
layers = []
while len(done) < len(slices):
    ready = sorted(k for k, s in slices.items() if k not in done and set(s["depends_on"]) <= done)
    assert ready, "Dependency cycle"
    layers.append(ready)
    done.update(ready)
assert layers == [sorted(layer) for layer in d["dependency_plan"]["topological_layers"]]
completed = {k for k, s in slices.items() if s["status"] == "complete"}
next_local = [k for k, s in slices.items() if k not in completed and set(s["depends_on"]) <= completed]
print("Inventory, ADR status, source digests, references and dependency graph verified")
print("Counts:", json.dumps(d["counts"], sort_keys=True))
print("Ready for local work (live setup may still be blocked):", ", ".join(next_local))
PY
```

After every implemented leaf: record actual evidence privately, recheck source hashes/inventory, update only corresponding statuses and resume the next dependency-ready leaf. New or changed source requirements invalidate stale signoff. Keep Kanban/cron continuation pointed at this ledger and the owner’s agent allocation; this audit does not change those systems.
