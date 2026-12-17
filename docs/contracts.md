# Integration contract

Proposed, transport-independent behavior for the first implementation. Start with an in-process fake and expose only operations used by a delivered slice. Treat operation names as design vocabulary until the first API schema is checked in.

## Commands and queries

| Operation | Inputs | Result |
| --- | --- | --- |
| conversation.primary | authenticated owner | current primary thread, created once on first use |
| conversation.send / conversation.history | thread ID, message or cursor | correlated reply or authorized transcript page |
| conversation.branch | source thread, selected exchange, title | dedicated thread with scoped context |
| conversation.reset | expected primary ID, idempotency key | new active primary without dispatching user text to the model |
| conversation.approve | approval ID, choice (once, session or deny), idempotency key | decision relayed to the exact run, prompt and generation that asked, or a not-pending conflict |
| conversation.autonomy | thread ID, on or off, idempotency key | thread whose coordinator prompts are answered once automatically, including any already waiting |
| project.create | key, title | project and starting policy |
| issue.create | project, title, optional scope, parent or epic | issue key and version |
| issue.list | project, filters, cursor, grouping | grouped board page with parent progress and matching child counts, or flat list |
| issue.children | parent ID, filters, cursor | child summaries with status, assignee and pending decisions for inline expansion |
| issue.move | issue ID, expected version, destination status, optional next sibling ID, explicit action and scope version | updated status and position, or unmet action, stale scope or active run conflict |
| issue.get | issue ID | current context including pending decisions |
| issue.propose | project, summary, scope and rationale | backlog issue and optional approval request |
| agent.create | profile definition, optional temporary issue | new identity, active coordinator only |
| roster.set | lead assignment, existing specialist IDs, expected version | revised assignment roster, active coordinator only |
| assignment.delegate | parent assignment, roster member, bounded instructions | authorized child assignment subject to E5 |
| message.send / message.list | issue, recipient and body or thread cursor | private issue conversation, no implicit dispatch |
| assignment.create | issue, scope version, profile, constraints | assignment or pending decision |
| worktree.handoff | child run lease, base, pinned result, checks | sealed contribution returned to the original delegator |
| integration.record | delegator lease, expected target head, handoff IDs, resulting revision, checks | recoverable assembly checkpoint and validation state |
| run.claim / run.heartbeat | authenticated worker, capabilities or lease | run manifest and fenced lease or no eligible work |
| run.append / run.finish | run, epoch, sequence, event or result | acknowledged sequence and state |
| artifact.submit | run lease, artifact, expected head, verified manifest | immutable revision |
| artifact.list / revision.get | filters and cursor, or revision ID | feed page or authorized evidence |
| preview.start / preview.stop | revision and purpose, or exact preview instance | authorized launch or teardown, independent of issue completion |
| preview.compare | two revision IDs and optional viewport | authorized before and after captures |
| review.record | issue, revision, expected head, verdict, feedback | review ID and optional follow-up |
| issue.complete | issue, expected version | completed issue or unmet conditions |
| agent.activity | specialist, authorized filters, cursor | activity without private guidance |
| experience.search | project, query, optional author, cursor | authorized solution notes across project agents |
| learning.save | scope, trigger, correction, canonical owner feedback reference | automatically active version for the authenticated specialist, deduplicated on replay |
| learning.list / learning.get | specialist, filters or learning ID | owner panel or specialist's own authorized entries only |
| learning.update | learning ID, expected version, text or status | owner edit, disable or retire |
| knowledge.search / knowledge.read | authorized scope, literal terms or path and heading | bounded excerpts with paths, line numbers and file digests |
| knowledge.write | scoped path, expected digest, Markdown, source reference | attributed revision and note link, review request or conflict |
| clarification.ask | issue, unresolved question, checked sources | new or existing open inbox item |
| skill.import / skill.rollback | source pin or bundle, or previous revision and binding | validated candidate or restored binding |
| skill.manifest / skill.syncReport | enrolled target, installed digests and status | compatible global revisions or recorded sync outcome |
| skill.draft / skill.revise | key, scope, base version, instructions, evidence | pending immutable draft revision |
| skill.review | draft revision, expected digest, verdict | recorded review and approved binding or pending configuration change |
| decision.resolve | decision, expected version, choice, target digest | single recorded outcome |
| credential.bind / credential.verify / credential.revoke | owner-selected reference, expected account and scope | redacted binding metadata or mismatch |
| automation.preview / automation.save | project, prompt, optional trigger and rules | interpreted plan or versioned definition |
| automation.pause / automation.resume | automation, expected version | scheduling state and next occurrence |
| automation.run / automation.stop | definition and inputs, or occurrence ID | new manual occurrence or cancellation request |
| automation.history | automation, cursor | occurrences, steps, linked issues and artifacts |
| workflow.preview / workflow.bind | project, optional issue, template version | effective steps, authority changes or recorded selection |
| workflow.get | issue and delivery attempt | pinned targets, evidence, decisions and action receipts |
| action.request | issue, scope, kind, exact target | denied, pending decision or authorized action |
| events.read | authorized scope and opaque cursor | ordered event page and next cursor |

Primary assignment creation is reserved for the owner and active coordinator. Route all lead requests through [E5](specs/execution.md#e5--delegation-authority), including retries and replacements.

The authenticated identity comes from the session or service credential. Never trust a caller-supplied actor. Mutations carry an idempotency key and expected resource version where applicable. A matching replay returns the original receipt. Reusing the key with a different payload is a conflict. Reject stale, unauthorized, expired or unsupported actions explicitly. Return current authorized state for resolvable conflicts.

## Example review

```json
{
  "operation": "review.record",
  "idempotencyKey": "review-web-1-02",
  "expectedIssueVersion": 8,
  "input": {
    "issueId": "WEB-1",
    "revisionId": "V2",
    "expectedHead": "V2",
    "verdict": "accept"
  }
}
```

The only domain event from that command is `revision.accepted`. The preview controller consumes this event to stop that revision’s review service. Refresh the issue to see the unchanged status. An explicit `issue.complete` checks completion criteria. A subsequent merge request supplies repository, branch and commit digest to `action.request`.

## Events and failure handling

Durable events carry a stable ID, kind, aggregate ID and version, correlation ID, timestamp and a minimal authorized payload. Example kinds include `issue.imported`, `assignment.queued`, `run.lost`, `revision.submitted`, `revision.changes_requested`, `decision.requested` and `action.reconciled`. Keep verbose run telemetry separate. A coordinator receives references and fetches authorized details.

Deliver at least once. Consumers persist a cursor after handling and deduplicate by event ID. A reconnect replays missed events. An expired cursor triggers a fresh snapshot and resume cursor. Publish in committed order through an outbox so a concurrent transaction cannot cause a missed event. Never infer exactly-once provider execution from local delivery.

Proposed run path is queued → leased → running → succeeded, failed or cancelled. A lost lease moves to reconciliation. A stop request fences further side effects and awaits worker confirmation or lease expiry. A successful run can still leave the issue blocked or awaiting review.

## Adapter conformance

Run the same scenario manually and through a fake coordinator. Substitute a second coordinator mid-issue and resume from a snapshot. Drop the connection after a mutation and replay it. Simulate a missing runtime capability, denied tool, duplicate webhook, stale lease and lost provider response. Assert the resulting issue, revision and external-action counts from the [logical model](data-model.md).
