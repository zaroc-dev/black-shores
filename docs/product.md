# Product brief

A user should be able to assign an issue from a laptop, leave the machine off, and later review the result from a different computer. Nothing should require a terminal session, forwarding a message to oneself or keeping an agent conversation alive.

## Who owns what

- **Owner** creates projects, sets priorities and autonomy, discusses plans, reviews output and decides what can happen unattended.
- **Orchestrator** interprets requests, plans, proposes, selects specialists, delegates, supervises and reports. One active orchestrator serves all projects and exclusively creates agents. The first deployment uses the existing Hermes installation named Shorekeeper. Another installation can choose a different coordinator or work manually.
- **Specialist** performs a bounded assignment. A lead can distribute work among multiple assigned subagents. The agent that delegates implementation owns assembly and validation of the combined result. Specialists can communicate directly in issue activity. A separate reviewer can assess them.
- **Black Shores** stores work, records evidence and decisions, checks authority, assigns execution leases and delivers updates. A replacement coordinator can recover open work from these records.

## Navigation

Start on [Home](specs/home.md) with a coordinator prompt above recent artifacts and pending decisions. Continue one primary conversation until `/new`, with dedicated threads for focused work. Navigation collapses on the left. The inbox opens on the right over the current view. Open a project directly to reach its views. Projects remain peers. Black Shores has no Organization entity or organization administration layer. The [workspace proposal](adr/0008-workspace.md) keeps the first installation in one shared navigation context.

| Project view | Purpose |
| --- | --- |
| Board | Prioritize cards and expand their subissues in place |
| List | Scan, sort and filter individual issues and subissues |
| Epics | Group related issues and inspect progress |
| Artifacts | Review the project's outputs in the same feed used globally |
| Activity | Trace assignments, status changes, reviews and decisions |
| Project knowledge | Open the project’s portion of the shared Markdown vault |
| Settings | Manage repositories, integrations, autonomy and permissions |

## The first complete journey

1. Create a project and an issue to improve a small web app. State what good looks like. Optionally select an agent. The board remains usable with Shorekeeper offline.
2. A worker checks out a specific base revision, runs the task and reports progress. Closing the browser has no effect on the run.
3. Open the board card. The running app, changed files and tests are immediately accessible. Inspect tool output only when needed.
4. Ask for a narrower sidebar. A second attempt reuses the work where possible. Compare the new revision to the one reviewed last time.
5. Accept the result. A merge, release or deployment follows its own project policy. Find both revisions later through the artifact feed.

Exercise the same flow with a shopping report generated from a fixture document. This case has no repository, branch, diff, PR or running app. A project must support it without fake Git metadata.

## Product boundaries

Design for one owner on a self-hosted installation. Keep a portable installation path and a documented API. Shared teams, hosted billing and tenant administration have no first-release requirements. License choice is open.

Optimize for laptop and desktop review. Keep the web interface usable at narrow widths for reading updates and answering decisions. Discord remains a convenient channel through the coordinator. Native mobile apps, offline synchronization, a full IDE, student-specific learning features and specialist CAD editors can wait.

The first deployment runs on an always-on Ubuntu server. A NixOS desktop is optional, with explicit wake approval. A NixOS installation should eventually be reproducible through a module. Neither a particular GPU nor a particular inference provider is required.

See the [build plan](build-plan.md) for delivery order. The feature specs describe the intended behavior across releases. Unsettled defaults are tracked in [open questions](questions.md).
