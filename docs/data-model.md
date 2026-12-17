# Logical data model

Draft for PostgreSQL. This is the contract to refine before migrations. Tables below group related entities. Each entity has a stable ID and creation time unless a composite key is given. References are foreign keys. Mutable aggregates carry a version for optimistic writes. Use UTC instants and opaque IDs in APIs, and project-local numbers for display. Store secret references only.

## Ownership and planning

| Entity | Key fields and constraints |
| --- | --- |
| Workspace | name, owner_actor_id. One automatic workspace initially under [ADR-0008](adr/0008-workspace.md) (proposed) |
| Actor | workspace_id, kind (human, coordinator, specialist, service), display_name, avatar_blob_id?, disabled_at |
| CoordinatorBinding | installation_id (unique), actor_id, generation. A handover increments generation and invalidates outstanding coordinator credentials |
| CoordinatorConnection | workspace_id (unique), adapter (`none` or `hermes`), url, version, updated_at. Set by the owner in the browser; the API key lives in a mode-600 file in `BS_CONFIG_DIR`, never in the database or events. Environment configuration overrides it |
| ExternalIdentity | actor_id, provider_instance, subject. Unique provider instance and subject within workspace |
| Project | workspace_id, key, title, next_issue_number, current_policy_id. Unique key within workspace |
| PolicyVersion | project_id, number, rules, author_id. Immutable and unique per project and number |
| Epic | project_id, title, description, position |
| Issue | project_id, number, epic_id?, parent_id?, title, status, priority, position, assignee_profile_id?, current_scope_id?, blocked_reason?. Unique project and number |
| ScopeVersion | issue_id, number, description, acceptance_criteria, allowed_targets, digest, author_id. Immutable |
| Dependency | issue_id, requires_issue_id. Unique pair, no self edge or cycle |
| Comment | issue_id, actor_id, body, visibility, revision_id?, anchor?, external_ref? |
| Repository | workspace_id, forge_instance, remote_id, display_path. Stable remote identity survives renames |
| ProjectRepository | project_id, repository_id, intake_enabled, account_subject, triggers. One intake default per repository |
| ForgeLink | repository_id, remote_issue_id, issue_id, upstream_version, last_synced_at, sync_state. Unique repository and remote issue |
| Delivery | source_instance, delivery_id, payload_digest, processed_at, outcome. Unique source and delivery |

Reordering updates Issue.position independently of priority and scope. Serialize moves against run starts and reject a move of an issue with an active run. Validate the sibling anchor within the same project, parent and destination status. Apply the authorized transition and the position change atomically.

Use project-qualified foreign keys for parent, epic and dependency edges. Only roots store epic_id. Lock the affected graph during parent or dependency changes. Reject cycles including a child waiting on its own parent when completion requires that child. Allocate project numbers atomically. Create the first scope and set the current pointer in one transaction. Historical scopes remain addressable. When a project has no approved scope yet, planning can proceed but execution cannot.

## Definitions and execution

| Entity | Key fields and constraints |
| --- | --- |
| Profile | workspace_id, specialist_actor_id (unique), origin (declarative, managed, temporary), current_version_id, temporary_issue_id? |
| ProfileVersion | profile_id, number, role, instructions_ref, runtime_preferences, environment_id, tool_requests, limits, digest |
| SkillVersion | workspace_id, key, revision, source_ref, digest. Unique key and revision per workspace |
| SkillBinding | skill_version_id and exactly one of workspace_id, project_id, profile_version_id. Project bindings may additionally restrict specialist_actor_id |
| Environment | workspace_id, backend, source_ref, lock_digest, isolation_requirements |
| ProjectShell (proposed) | project_id, environment_id, relative_flake_path, shell_name, is_default. At most one default per project. Snapshot resolved shell, flake digest, platform and enforced isolation policy in the run manifest |
| Worker | workspace_id, name, capabilities, capacity, last_seen_at, enabled, wake_policy |
| Assignment | issue_id, automation_occurrence_id?, scope_id, profile_version_id, parent_assignment_id?, replaces_assignment_id?, requested_by, base_revision_id?, instructions, constraints, state |
| LeadRosterMember | lead_assignment_id, specialist_actor_id, assigned_by, assigned_at, revoked_at?. Unique active membership per assignment and specialist. Exclude the lead itself |
| AgentMessage | issue_id, sender_actor_id, recipient_actor_id, reply_to_id?, body, artifact_refs, sent_at. Replies stay within the same issue |
| Session | runtime, worker_id, provider_session_ref, issue_id, last_seen_at. Optional and disposable |
| Worktree | issue_id, worker_id, repository_id?, base_ref?, snapshot_ref?, state, expires_at. A scratch directory is valid for non-code work |
| WorktreeHandoff | child_run_id, delegator_actor_id, target_worktree_id, base_ref, result_ref, checks_ref?, state, integrated_ref?. Unique child run and target worktree |
| Run | assignment_id, attempt, worker_id?, worktree_id?, session_id?, runtime, model, input_manifest, lease_epoch, lease_until, state, result, usage?, started_at?, finished_at? |
| RunEvent | run_id, sequence, lease_epoch, kind, redacted_payload, occurred_at. Unique run and sequence |

A profile describes the intended specialist. An assignment pins the actual profile version and scope. Internal delegation references a parent assignment. Serialize roster changes and lead delegation against that parent. Require two distinct active members and resolve the target profile to an active member. Record the lead in requested_by. Agent messages appear in issue activity independently of assignments and public comments. A retry increments attempt on the same assignment. A revision request creates a new assignment with a base revision. Switching specialists creates a linked replacement assignment. Keep the resolved skill digests, environment, policy version and input references in the run manifest.

Enforce unique assignment and attempt, at most one live attempt per assignment and one writer per worktree. Concurrent writers use different worktrees. Readers may share a read-only checkpoint. Derive the handoff recipient from the original delegating actor. Pin each contribution to its immutable result and record the integration checkpoint before cleanup. On recovery reconcile the target against that checkpoint before reapplying a contribution. A worker heartbeat alone cannot renew a run. Require its current lease epoch. Preserve a lost run until a reconciler decides whether it is safe to retry.

## Vault and skill distribution

Markdown files and attachments are authoritative. PostgreSQL tracks permissions, history and delivery. Derive backlinks and tags from files. Keyword search must work on the authorized files without a database text index.

| Entity | Key fields and constraints |
| --- | --- |
| VaultRoot | workspace_id, project_id?, visibility, storage_ref. Private, shared or project-scoped |
| VaultPathPolicy | root_id, relative_path, mode (read-only, review, write). Apply the most specific authorized rule within the root |
| VaultFile | root_id, relative_path, current_digest, media_type. Unique normalized path per root |
| VaultRevision | file_id, digest, snapshot_ref, actor_id?, origin, source_ref?, restored_from_id?, recorded_at. Allow external edits with unknown author |
| Clarification | issue_id, question_key, question, checked_refs, inbox_item_id, answer_comment_id?. Unique open question per issue and key |
| SkillDependency | skill_version_id, kind, requirement, pinned_dependency_id?. Resolve transitive skill dependencies before activation |
| SyncTarget | workspace_id, device_key, runtime, adapter_version, last_seen_at. Standalone devices need no execution worker |
| SkillInstall | target_id, skill_key, desired_version_id?, installed_version_id?, managed_digest?, state, last_error?, synced_at?. Unique target and key |

Retain source commit and bundle digest on SkillVersion. Derive managed usage from run manifests separately from installation status. For vault reads used in a decision, retain file and digest references within the authorized run. Read access is rechecked when following references.

**Implemented in PC-10 (migration 012).** Roots are a path convention under `BS_VAULT_DIR` rather than rows: `projects/<KEY>/`, `shared/` and owner-only everything else. `vault_file` keys on the normalized path, `vault_revision` stores immutable snapshots in the database, `vault_path_policy` keys on a path prefix, `vault_conflict` keeps rejected saves and `vault_proposal` holds agent edits awaiting review. `clarification` is unique per issue and key for its whole life, so a retry after the answer returns the answer; inbox display reads it directly rather than through `decision_request`. SkillDependency, SyncTarget and SkillInstall are not implemented yet.

## Experience and Learnings

Use the specialist Actor for identity and the linked Profile for versioned configuration. Derive activity from assignments, runs and reviews. A new model or avatar does not fork history. Scope all source lookups by current access.

| Entity | Key fields and constraints |
| --- | --- |
| ExperienceNote | specialist_actor_id, run_id, outcome, short_summary, evidence_ref. Shared within the project derived from the run, subject to source access |
| Learning | specialist_actor_id, project_id?, current_version_id, state, superseded_by_skill_version_id?. Private to specialist and owner. Default project is source project. States are active, disabled, retired or superseded |
| LearningVersion | learning_id, number, trigger, avoid, preferred_action, author_id, digest. Unique learning and number |
| SkillDraft | workspace_id, proposed_by, key, base_skill_version_id?, target_binding, current_version_id, state, published_skill_version_id? |
| SkillDraftVersion | draft_id, number, trigger, instructions_ref, target_scope, digest, editor_id. Immutable and unique per draft and number |
| GuidanceEvidence | learning_version_id or skill_draft_version_id (exactly one), canonical_feedback_id, source_issue_id. Unique source per version |

Deduplicate learning capture by specialist and canonical feedback across versions, including disabled entries. The owner panel derives usage from pinned versions. Keep personal guidance and its evidence out of shared activity and search.

Bind skill review to the immutable draft version, scope and base. Record reviewer and outcome in domain events. Derive the target binding from the approved version. A project-specific skill may further restrict its audience to a specialist within that project. Enforce both constraints in SkillBinding. Pin selected LearningVersion IDs in Run.input_manifest. Drafts never appear in SkillVersion lookups. See [Learnings](specs/learnings.md).

**Implemented in PC-10 (migrations 013–014).** `experience_note` links to an issue rather than a run until runs carry real manifests. `learning` is unique per specialist and canonical feedback reference (`message:<id>` or `review:<id>`). `context_manifest` stands in for `Run.input_manifest`, pinning learning and skill version IDs. Skill review uses `skill_draft`, `skill_draft_version`, `skill_draft_evidence` (evidence attaches to the draft, not to each version), `skill_version` and one `skill_binding` per key with an optional project. The superseded learning state and per-specialist skill audiences are not implemented yet.

## Automations

| Entity | Key fields and constraints |
| --- | --- |
| Automation | project_id, title, enabled, current_version_id, created_by, next_due_at? |
| AutomationVersion | automation_id, number, prompt, trigger_kind, trigger_config, time_zone?, constraints, required_outputs, ordered_steps, digest. Immutable |
| AutomationOccurrence | automation_id, version_id, trigger_key, scheduled_for?, source_event_id?, issue_id?, state, reason?. Unique automation and trigger key |
| AutomationStep | occurrence_id, step_key, state, evidence_refs, decision_request_id?, workflow_run_id?. Unique occurrence and step key |

Use the scheduled instant, canonical event identity or manual request key to deduplicate triggers across retries and definition edits. Atomically claim the occurrence, pin the definition and enqueue work through the outbox. Link an issue before dispatch. Include the occurrence ID on resulting assignments so repeated investigations on one issue remain distinguishable. An occurrence can span several agent runs. A delivery workflow has its own target and authority checks.

## Outputs and decisions

| Entity | Key fields and constraints |
| --- | --- |
| Artifact | issue_id, name, kind, purpose (intermediate or deliverable), required, current_revision_id |
| Revision | artifact_id, number, run_id, producer_id, previous_id?, manifest_digest, source_commit?, summary. Unique artifact and number |
| Blob | workspace_id, digest, storage_key, size, media_type, availability. Unique workspace and digest |
| RevisionFile | revision_id, relative_path, blob_id. Unique revision and normalized path |
| PreviewRecipe | revision_id, build_or_source_ref, environment_digest, entry_point, fixture_ref?, retain_until?. Immutable restart inputs |
| Preview | recipe_id, purpose (review or recheck), worker_id, lease_epoch, lease_until, route_id, service_ref, state, stopped_at?. Unique opaque route per launch |
| PreviewCapture | revision_id, blob_id, sanitized_route, viewport, captured_by, captured_at. Compare captures by revision without launching a service |
| Review | revision_id, actor_id, verdict, feedback?, compared_to_id?, followup_assignment_id? |
| DecisionRequest | issue_id, action, scope_id, policy_version_id, target_digest, summary, state, expires_at, resolved_by?, resolved_at?, reason? |
| ConversationThread | workspace_id, owner_actor_id, kind (primary or dedicated), project_id?, issue_id?, title, coordinator_actor_id?, source_message_id?, state, archived_at?. At most one active primary per workspace and owner |
| ConversationMessage | thread_id, sequence, sender_actor_id, body_ref, reply_to_id?, correlation_id. Unique thread and sequence. A delayed reply retains its originating thread |
| ConversationApproval | message_id, provider_run_id, provider_prompt_id, provider_generation?, command, description, choices, state (pending, answering, answered, expired or failed), choice?, decided_by (owner or auto)?, decided_at?, error?. Unique run and prompt. A thread's `auto_approve` flag answers new prompts once |
| ConversationToolCall | message_id, provider_run_id, started_seq, call_id?, tool, input_preview, output_preview?, state, duration_ms?. Untrusted display text. Unique run and sequence; the message keeps the last event sequence read |
| CoordinatorSession | thread_id, coordinator_actor_id, adapter, session_ref, state. Session references cannot span threads |
| Iteration | thread_id, number, scope_id?, revision_id?, state. Unique thread and number. A discussion cycle can span multiple attempts |
| InboxItem | actor_id, issue_id?, thread_id?, iteration_id?, category, decision_request_id?, event_id, read_at?, resolved_at? |
| ForgeAccount | workspace_id, forge_instance, remote_subject, git_name, git_email. Distinct from the internal actor requesting work |
| CredentialBinding | workspace_id, version, account_id?, provider, host, secret_ref, resource_scope, capabilities, expires_at?, revoked_at? |
| CommitContribution | repository_id, source_commit, resulting_commit, run_id, actor_id, public_alias, role. Allow many contributors to one result |
| WorkflowVersion | workspace_id, key, version, definition_digest, steps, created_by. Immutable |
| WorkflowBinding | project_id, issue_id?, workflow_version_id, selected_by. One active default per project and optionally one override per issue |
| WorkflowRun | binding_id, workflow_version_id, issue_id, scope_id, target_digest, state. Pin one instance per authorized delivery attempt |
| WorkflowStep | workflow_run_id, step_key, target_digest, state, evidence_refs, external_action_id?. Unique run, step and target |
| ExternalAction | issue_id, requested_by, credential_binding_id?, binding_version?, effective_account_id?, kind, target_ref, target_digest, authority_ref, idempotency_key, state, provider_ref?, last_error? |
| CommandReceipt | workspace_id, actor_id, operation, idempotency_key, request_digest, result_ref. Unique first four fields |
| DomainEvent | workspace_id, event_id, aggregate_kind, aggregate_id, version, actor_id, kind, payload, correlation_id |
| OutboxDelivery | event_id, destination, attempts, next_attempt_at, delivered_at?, last_error. Unique event and destination |

Allow one live review preview per revision. A recheck has its own lifecycle. Preview lease renewal follows open review state independently of the coding run. Store element anchors on revision-bound comments and restrict referenced captures to that revision.

Keep revisions, reviews and decision history append-only. A pending decision can be resolved once. The request row projects its current state from the decision events. Current pointers must reference a revision of the same artifact or version of the same parent. A revision's run must belong to its issue. Resolve conflicting reviews by explicit latest owner decision recorded in serialized order. Retain all earlier verdicts. Revoking a grant records a new event. A review ID is never valid as external authority.

## Transaction boundaries

**Reset primary conversation.** Lock the owner’s active primary, check the expected thread ID and archive it. Create its successor, event and idempotent command receipt in the same transaction. Allocate a fresh adapter session on the next send. Leave dedicated threads, inbox targets and execution leases untouched.

1. **Import.** Claim delivery, resolve the unique link, create or reconcile issue and scope, and append an event atomically. Different delivery IDs for one external issue converge on the same link.
2. **Submit result.** Verify lease, stage and verify bytes, lock artifact, allocate revision, attach files, advance pointer and append event. Garbage-collect unattached staged bytes after a grace period.
3. **Request changes.** Lock issue and artifact, check expected version and head, insert review and one follow-up assignment, update status and write event plus receipt together. A scope change leaves dispatch blocked pending authority.
4. **Accept.** Check head and insert a review, receipt and event. No issue completion, dispatch or external action. A stale head returns a conflict with both IDs.
5. **Authorize an external action.** Serialize resolution, bind grant to exact target, create one pending action and queue delivery. Revalidate before sending. Keep network calls outside the transaction.
6. **Advance a workflow.** Consume independent review, CI and acceptance events against one pinned target. Lock the workflow step and create at most one action for it. Never upgrade permissions from a replayed event. See [F3](specs/delivery.md#f3--delivery-workflows).

Index root cards by project, status and position, child rows by project, parent and position, inbox by recipient and unresolved state, feed by workspace through project and revision creation time plus ID, dispatch by state and lease expiry, and replay by workspace and cursor. Paginate grouped boards by parent after checking for matching children. Count all visible children for progress independently of the active filter. Paginate with stable tie breakers. Test transaction races against PostgreSQL.

## Minimal fixture

Project WEB has issue WEB-1, scope S1 and assignment A1. Run R1 creates artifact Dashboard with revision V1. Feedback on V1 creates A2. R2 creates V2 on the same artifact. An acceptance of V2 adds one review. There are still two revisions, two assignments, one open issue and zero external actions. Repeat with a report and no Repository, ForgeLink or Preview rows.
