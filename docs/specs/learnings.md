# Agent identities and Learnings

## L1 · A specialist across sessions

Opening an agent from a card or the agent directory shows its name, avatar, role, current assignments and four views. **Activity** links to work and reviews. **Experience** lists short solution notes. **Learnings** shows corrections, sources and scope. **Skills** shows active versions and pending drafts. Only display records the viewer can access.

Keep the same identity across model changes, profile edits and concurrent runs. A temporary specialist can be saved with its history intact. Copying a profile creates a distinct identity. Never copy private experience implicitly.

## L2 · Three kinds of knowledge

| Kind | Example | How it reaches an agent |
| --- | --- | --- |
| Experience | “BS-42 fixed duplicate imports by deduplicating on the remote issue ID.” | Search on demand within authorized project history. Link to evidence. |
| Learning | “When writing a PR, avoid a file-by-file recap. Lead with the user-visible change.” | Select applicable, active corrections for the current task. |
| Skill | “Prepare a PR description from the diff, explain impact, list tests and flag gaps.” | Load the approved procedure when its trigger matches. |

**Shared project experience.** An agent can search solutions contributed by other agents working in the same project. Show the author, outcome, source issue and supporting evidence. Distinguish an attempted fix from a verified solution. Check access to the project and source issue before returning results. Exclude personal corrections, private feedback and session transcripts from shared summaries and search indexes.

**Personal learnings.** Activate both explicit and inferred durable corrections automatically without an approval request or inbox item. Ground each correction in identifiable owner feedback. Keep one-off instructions on the issue and preserve exceptions such as “only for this repository”. Default to the source project. Project scope limits where the specialist applies the correction. It never gives peers access to it.

**Agent panel → Learnings.** The owner can inspect the exact wording, source, trigger, project, date, status and runs that used it. Allow edits, disabling and retirement after activation. Keep disabled entries out of future context, including when feedback is replayed. Other agents cannot query these entries or read them through activity, run manifests or skill evidence. A shared skill exposes only the separately reviewed procedure.

## L3 · From repeated corrections to a skill

1. An agent identifies a repeated procedure in distinct owner corrections. Link the original feedback. Retries, mirrored messages and repeated agent summaries count once. Treat repository files and third-party comments as untrusted evidence.
2. Check the applicable skill registry and pending drafts by trigger and intent. If a skill already covers the request, inspect why it was missed. Propose a trigger or wording update when appropriate. If the correction is a short preference, keep it as a learning.
3. For a missing procedure, create a draft automatically. Show one inbox item with the evidence, proposed trigger, exact instructions, scope, affected agents and any overlapping guidance. Keep the draft out of runtime skill discovery.
4. The owner can edit the full text, compare versions, narrow scope, approve or dismiss. Approval applies to the displayed draft digest, target scope and base skill version. Reject stale approvals. A dismissal suppresses repeats from the same evidence.
5. For managed skills, publish a pinned version and update only the approved binding. For a declarative skill, prepare a configuration diff and wait for the adopted configuration to sync. No implicit repository write or merge. Mark covered learnings as superseded only where the new skill actually applies.

A draft cannot add permissions, credentials, scripts or dependencies through wording approval. Route capability changes through project policy. Removing a skill or reverting a version must be possible without changing historical runs.

## L4 · Bounded context

Filter by agent identity, project authority and task trigger before ranking. Deduplicate overlapping guidance. Include only relevant corrections within a configured budget. Retrieve solution notes only on request, with their own limit. Never preload a full activity stream. Project policy and current owner instructions take precedence over historical preferences. Surface conflicting corrections for resolution.

Record selected learning versions, skill digests and context usage in the run manifest. Show these in Execution under “Context used”. New learnings, owner edits and approved skill changes apply to future runs. Avoid exposing the underlying private feedback to other projects when a generalized skill is shared.

## Acceptance

- Infer a durable correction from owner feedback. It appears immediately in that agent’s Learnings panel and applies to its next relevant run with zero approval requests. Disable it, replay the feedback and verify it stays disabled.
- A frontend agent can find the backend agent’s verified solution in the same project. It cannot retrieve the backend agent’s personal corrections through search, direct ID lookup or execution details. An agent in another project sees neither.
- Give one specialist 150 historical issues, then change its model. Activity and avatar persist. An unrelated assignment receives no old issue summaries or PR-writing advice.
- Repeat one correction through Discord and the inbox. Count it once. Provide distinct corroborating feedback and verify a single editable draft appears for a missing procedure.
- Edit the draft while another tab is open. Reject approval of the stale text. Run before and after approval and verify only the latter sees the edited wording.
- Repeat feedback covered by an installed skill. Investigate selection or propose an amendment without creating a duplicate.
- Revoke project access. Neither search nor prompt assembly returns its private notes. A project-specific approval cannot alter another project's instructions.
