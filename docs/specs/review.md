# Review and artifacts

## R1 · Issue workspace

Open directly to the most useful evidence. While planning, show requirements and scope. When blocked, show the question or failure. In review, prefer the nominated deliverable, with a diff and tests for code lacking a visual result. Retain the selected tab during live updates.

| Surface | Required behavior |
| --- | --- |
| Overview | Requirements, current plan, criteria, children, dependencies, progress and remaining concerns |
| Preview | Current revision, version selector, open separately, refresh, clear expired or unavailable state |
| Changes | Base-to-head and last-reviewed-to-current diff, changed files, test results and revision-specific comments |
| Files | Browse authorized workspace paths and download retained outputs without exposing host paths or secrets |
| Execution | Timeline of messages, tool inputs and results after redaction, failures, retries, usage when reported, interrupt and supported steering |

Show provider-reported events only. Debug detail is opt-in. If the runtime cannot steer, allow the owner to queue a follow-up or stop and restart. Full terminal access and editing are deferred.

For delegated implementation, default the parent review to the integrated diff, preview and checks. Link each contribution to its worktree result in Execution. Independently reviewable subissues retain their own review history.

## R2 · Feed and storage

An artifact is a named output such as “Dashboard preview” or “Shopping report”. A revision is immutable evidence from one attempt. A run can produce many outputs. Record author, issue, source run, creation time, type, content digest and source revision when applicable.

Use one centered, vertically scrolling column for the global and project feeds. Give every artifact a large uncropped preview, with the producer, project, issue and verdict above, then the title, type, revision and review action below. Opening the preview selects that exact revision. Closing review preserves feed position and filters.

The global feed includes outputs across projects. Default to the latest deliverable per artifact, newest first. Show revision count, project, issue, producer and review state. Provide filters for project, producer, type and status, a full revision history and a toggle for intermediate outputs. Open any entry in its original issue context.

Start with text, sanitized Markdown, images, downloadable files and isolated web previews. Provide a download fallback for unsupported content. Extend with PDFs, tables, 3D models and PCB viewers as demand warrants.

Keep the interactive preview running throughout review and stop it when review ends. Retain relaunch inputs for rechecks and agent screenshots for side-by-side comparison. See [application previews](previews.md) for lifecycle and element comments. Never point an old revision at a newer running build. Offer restart only when its inputs remain available. Expose retention and expiry. Deleting a disposable workspace must leave retained deliverables intact.

## R3 · Review commands

- **Accept revision** records the owner, timestamp and immutable revision ID. Leave issue status unchanged. Do not merge, publish, deploy, close an external issue or approve a sibling output.
- **Request changes** requires actionable feedback and a base revision. Record the review and create one follow-up assignment. Reuse an eligible session or reconstruct context from the issue, workspace snapshot and comments. Changed scope requires fresh authorization.
- **Reject** records why the output is unsuitable and leaves the next step to the owner.
- **Complete issue** is a distinct command. Proposed default checks outstanding children, required current revisions and unresolved blocking requests.
- **Merge, publish or deploy** uses the [project action policy](trust.md) and identifies the exact target. A policy may automate it independently of the review command.

Keep previous reviews visible. If a newer revision arrived while the owner was reviewing, show the difference and require an explicit choice before acting. Never transfer acceptance across revisions.

## Acceptance

- From a board card, request changes on v1, review v2 and compare against v1. The feed shows v2 and retains v1 with its feedback.
- Accept one of two deliverables. The second remains unreviewed, the issue stays open and no external command is queued by acceptance.
- Stop the preview and delete its workspace. Retained files remain downloadable. Old links report expiry and never serve the next build.
- Complete a report review with no Git connection. No code-specific step blocks completion.
