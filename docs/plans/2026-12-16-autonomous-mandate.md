# Full-product autonomous delivery mandate

> **For Hermes:** Execute bounded slices with `subagent-driven-development`; use the project's durable Kanban board for cross-session handoffs and retain evidence for each acceptance criterion.

**Goal:** Deliver a genuinely usable owner-facing application satisfying the product brief, accepted ADRs and feature acceptance scenarios—not merely the fixture review demonstration.

**Architecture:** Keep the existing Rust/Axum/PostgreSQL/SvelteKit stack and one authoritative domain command path. Keep coordination replaceable; connect the existing Hermes deployment through a supported adapter without taking over its lifecycle. Preserve manual operation when the coordinator is unavailable.

**Tech stack:** Existing pinned Nix toolchain, Rust/Axum, PostgreSQL, SvelteKit, repository browser and integration tests.

## Owner's expanded direction

The owner approved continued autonomous implementation and verification against the documentation. Immediate usability gaps are project creation, epics, specialist management and actual communication with Shorekeeper through the app. Hosting must be convenient from the private network, not require an SSH tunnel. Forge integrations may include complete registration/configuration templates when the owner must create a GitHub/GitLab app. These templates are permitted setup boundaries, not permission to fake working integrations or register external apps automatically.

Switch implementation agents on genuine quota exhaustion, preserving progress. If all usable agents are limited, checkpoint and resume after reset. Do not confuse permission denials, broken authentication or test failures with quotas. Never weaken permissions, change global provider settings, extract subscription tokens or enable extra billing to keep work going.

## Source of truth and ledger

Read `product.md`, `build-plan.md`, `contracts.md`, `data-model.md`, every ADR and each feature specification. A requirements inventory and detailed execution plan live alongside this mandate once the audit completes. The private local delivery ledger maps every requirement to implementation, tests, evidence, remaining work or a concrete external-setup dependency.

Accepted ADRs remain constraints. Proposed ADRs remain proposals; do not silently relabel them accepted. Resolve ordinary implementation details with the safest documented approach and record assumptions. Do not shrink requirements to make the existing implementation appear complete. Later-product exclusions remain excluded unless the owner expands scope again.

## Delivery sequence

1. Verify complete ADR/spec inventory and current implementation evidence; agree concrete API contracts before parallel implementation.
2. Close owner-management gaps: durable projects, epics and issue membership, settings and specialist management respecting coordinator-only agent creation.
3. Deliver real persistent primary/dedicated conversations and `/new`; connect the existing coordinator through an adapter and durable, correlated delivery. No echo/mock response may be labelled live Shorekeeper.
4. Provide authenticated LAN/VPN deployment with reproducible start/stop and recovery. Keep the local owner stub loopback-only; do not simply rebind it to an external interface. Keep databases, management tools and provider credentials private.
5. Execute the documented real-worker, isolated-checkout, preview, delegation/assembly, knowledge/learnings/skills, forge, automation and portability slices, using the acceptance ledger to determine dependencies.
6. Run independent spec review, then quality/security review; freeze writers for the complete check command and fresh live-browser verification through the actual private-network access path.

The durable board can split these milestones into smaller exclusive lanes. Prefer Claude for frontend and agy for backend/integrations as previously requested; a different installed authenticated agent may pick up the same bounded lane when the preferred one is limited. Do not allow two workers to edit the same paths concurrently. A fallback receives exact changed paths, outstanding tests and review state, not just a vague task title.

## Completion criteria

- The owner can create, edit and use projects, epics and issue relationships without seed editing or developer commands.
- Specialist operations respect accepted identity, coordinator and delegation authority rules; UI controls route real commands rather than inert forms.
- Owner conversation persists across visits, `/new` resets only the primary conversation, and actual coordinator replies arrive in the correct thread with clear failure/offline states.
- Real bounded work survives browser closure and worker interruption, yields retained reviewable artifacts, and does not conflate run success, acceptance, completion or external delivery.
- Every applicable documented acceptance scenario has automated evidence or an explicit genuinely external owner-setup dependency. A green old fixture suite is not sufficient.
- Private-network access is verified in a real browser, including authentication, CSRF/origin boundaries, persistence and reconnect behavior. No public ingress or unauthenticated owner-stub exposure.
- GitHub/GitLab setup templates specify required permissions, webhook verification, secret references and approval gates. Fake adapters prove conformance; real external mutations remain separately approved against exact targets.
- No placeholder buttons or fake live integrations are presented as completed features. A setup dependency must be visible and actionable.
- Backup/restore, operation/recovery instructions and tests match the delivered installation.

## Safety and execution boundaries

Preserve existing uncommitted changes and ignored local application state. Do not reset the working tree or database. No commits, pushes, PRs, external app registration, provider purchases, public DNS/ingress changes or unrelated homelab changes without explicit approval. Keep credentials, private prompts/data, generated workspaces and machine-specific deployment values out of tracked files. Use local configuration and credential references; never paste credentials into chat or logs.

Review results, test output and reachable artifacts—not process exit codes or worker claims alone. Preserve the running app during tests. A blocked external registration step must not halt unrelated implementable work or cause the entire product to be falsely marked complete.

## Durable continuation

Use a project-specific persistent board and periodic recovery pass. Each pass reads the latest ledger, active claims/processes and exact prior failure before acting. Avoid duplicate workers. Record legitimate quota reset times and backoff rather than polling paid models in a tight loop. Continue after reset, and disable the recovery job after the complete product gate passes or the owner stops the mandate.

Send updates only for meaningful shipped milestones, actionable owner setup, changed blockers or the final usable-app handoff. Preserve honest scope; do not announce the full product ready while documented usability gaps remain.
