# Automations

## A1 · Describe a routine

Start with a prompt in Automations or ask Shorekeeper in conversation. The minimum manual routine is a prompt in a project. Infer a suggested title. When the request includes timing or constraints, show the original prompt alongside the interpreted trigger, next occurrence in local time, required results and allowed actions. Let the owner edit either before enabling it. An ambiguous time or destination should prompt one focused clarification.

The coordinator chooses the research or implementation method and delegates within existing permissions. Black Shores evaluates triggers, checks limits, records results and enforces any fixed steps. A new coordinator can read the stored definition.

## A2 · Examples

**Weekly discounts**

> Every Sunday at 18:00, check next week's offers for chicken breast, rice and Pepsi Max at Aldi, Lidl and Rewe. Use my usual stores. Show the unit price, source and validity dates. Flag anything you couldn't verify.

Proposed interpretation for a Berlin-based owner:

| Field | Value |
| --- | --- |
| Trigger | Sunday at 18:00, Europe/Berlin |
| Required output | One report artifact with sources and dates |
| Completion | Put the report in the feed. Ask in the inbox if the store location is missing |

The owner can type the prompt alone. The structured fields are editable. A requirement for a report can be checked by the platform. Source quality still needs judgment. A fresh weekly report is a separate occurrence. Corrections to that report create revisions within the same occurrence.

**Failed CI**

> When CI fails on a PR assigned to Shorekeeper, investigate the failure and propose a fix.

Match a verified failure event on the linked repository and PR. Attach the findings to the linked issue. Treat CI output as untrusted evidence. A proposed fix does not authorize a push.

**Prepare a release**

> Summarize user-facing changes since the last release and prepare release notes.

Run manually with a chosen repository and version. Optional ordered steps require a draft artifact, an owner decision on that revision and a named [delivery workflow](delivery.md#f3--delivery-workflows) for publication. Editing the draft invalidates the prior decision. A missing workflow leaves a draft only.

## A3 · Trigger, execute and observe

Support manual invocation, a schedule with an explicit time zone, or a verified event with filters. Show the next few scheduled occurrences. Use the same definition for Run now. Previewing a definition must never start work. Expose pause, resume, edit, run history, current blockers and linked artifacts.

Pin one definition version per occurrence. Treat schedule edits as changes to future occurrences. Keep retries on the original occurrence and recheck current authority before dispatch or external writes. Avoid recursive triggers from the automation's own events. A disabled permission, missing coordinator or unsupported capability cannot trigger a fallback with broader access.

Proposed defaults:

- Avoid overlapping scheduled runs. Record skipped triggers. On recovery, surface missed times and offer a catch-up run rather than replaying a backlog automatically.
- Reuse an existing linked issue for event-driven work. Otherwise create an issue for the occurrence so ordinary assignment, artifact and approval rules apply. Group routine issues under the automation in history and keep them off the main board unless promoted. Always surface pending decisions in the inbox.
- Pausing prevents new automatic starts. Stopping an active occurrence is a separate action. Show already completed external actions.
- An optional sequence can require an artifact, run a named check, wait for a decision or invoke a permitted workflow. A failed gate stops dependent steps. Record evidence and resume at the next incomplete step.

## Acceptance

- Save a prompt-only manual routine and invoke it twice deliberately. Replaying a request creates no additional occurrence.
- Preview a Sunday schedule across a daylight-saving change. Verify local time stays at 18:00. Restart the scheduler at the trigger boundary and produce exactly one report for that slot.
- Replay a CI event. Only one investigation appears on the linked issue. Its own updates do not retrigger it.
- Edit a routine while the coordinator is offline. The queued occurrence retains its definition. A revoked permission still blocks execution.
- Accept a release draft, replace it and retry publication. Require new evidence for the changed revision. With no delivery rule, neither acceptance nor prompt text publishes anything.
