# Black Shores

A self-hosted workspace for assigning work to agents and reviewing what they produce. A project can be a repository, a university module, a trip or a design for a 3D printer. You own the priorities and decide what ships.

**Interactive prototype.** The SvelteKit UI runs with synthetic projects, agents and outputs. Changes stay in browser storage. The optional Axum service migrates a local PostgreSQL database and reports readiness. It does not store prototype data yet. No agent, forge, host, scheduler or external account is contacted.

## Run locally

From the repository root on Linux with Nix flakes enabled, run

```sh
nix develop
npm --prefix apps/web ci
tools/dev
```

Open the loopback address Vite prints. Settings shows database readiness. Ctrl+C stops the web process and API. Run `tools/dev stop` to stop PostgreSQL. `tools/dev migrate` starts the database and applies migrations without launching the UI. With the API stopped, `tools/dev reset` moves the development cluster to a timestamped backup and creates a new one. State lives under the ignored `.local/` directory. PostgreSQL uses a private Unix socket. The API listens on 127.0.0.1 port 3210. Set `BS_ADDR` to choose another loopback address. The browser tests use a free port, so they can run while `tools/dev` is up.

For the UI alone, use `npm --prefix apps/web run dev` after installing the dependencies. For a portable copy, run `npm --prefix apps/web run demo` and open `.local/demo/demo.html` in a browser. The file embeds the UI, icons and font. File and development origins have separate browser storage. Use Settings → Reset prototype to clear the current origin. Use sample information only.

## Try the prototype

- Ask “What is blocked?” on Home. Continue in a thread, return Home and enter `/new`. Browse earlier conversations under Shorekeeper → History.
- Open the navigation menu and choose Atlas. Expand **1/2 subissues** under WEB-12. Filter by Echo to see the blocked child in its parent’s column. Open its decision, inspect the discussion and return to it.
- Drag WEB-17 into Todo to authorize and queue it. Move it into In progress to start the sample run. The card locks until the run stops or submits a result. The ellipsis menu also supports moving cards.
- Open **Dashboard preview** on Home or WEB-1 in Atlas. Select the sidebar, request a narrower layout and send feedback. Choose **Start next iteration**, then **Submit sample result**. Compare revisions, accept v2 and complete the issue separately. Select Show all revisions in the single-column Artifacts feed to see both versions. The dashboard is a trusted local component with two sample layouts.
- Inspect the shopping report, approve edited skill wording, browse an agent’s Learnings, search Knowledge for “Freigabe” or run a sample automation. Infrastructure and policy screens illustrate intended controls. All effects are simulated, including wake approval. Attachments record the selected filename only.

## Checks

Inside the development shell, run `tools/check` after installing web dependencies. It runs the documentation check, Rust formatting and Clippy, a PostgreSQL test on a fresh isolated cluster, web formatting, type checks, both builds and browser tests. Use `CHROME_BIN` to select a Chromium executable. By default the script looks for Google Chrome and otherwise uses Playwright’s installed Chromium. Run `cargo fmt` and `npm --prefix apps/web run format` to format sources. The database test can also run separately with `tools/test-db`.

The [build plan](docs/build-plan.md) describes the path to durable work and real adapters. Its exit tests are targets. The current prototype exercises the user experience with local fixtures.

## Start here

1. Read the [product brief](docs/product.md) for the intended experience and scope.
2. Check the [decision register](docs/adr/README.md) for accepted decisions and proposals.
3. Follow the [build plan](docs/build-plan.md) in order. Each slice has a visible result and a test.
4. Use the [data model](docs/data-model.md), [integration contract](docs/contracts.md) and [agent instructions](AGENTS.md) while implementing a slice.

## Feature specifications

| Area | What to look for |
| --- | --- |
| [Home and navigation](docs/specs/home.md) | Coordinator prompt, recent work and the approval drawer |
| [Board and intake](docs/specs/board.md) | Projects, epics, issues, assignments, forge sync and inbox |
| [Review and artifacts](docs/specs/review.md) | Preview, feedback, files, diffs, history and the global feed |
| [Application previews](docs/specs/previews.md) | Review lifetime, revision rechecks, screenshots and element comments |
| [Delegation and execution](docs/specs/execution.md) | Orchestrators, profiles, skills, runtimes, workers and recovery |
| [Agent identities and Learnings](docs/specs/learnings.md) | Experience, owner corrections and reviewable skill drafts |
| [Shared knowledge vault](docs/specs/knowledge.md) | Markdown, keyword lookup and clarification requests |
| [Skills registry](docs/specs/skills.md) | Import, review, rollback and standalone CLI distribution |
| [Project execution environments](docs/specs/environments.md) | Proposed project shells and Linux sandbox trial |
| [Automations](docs/specs/automations.md) | Prompt-driven routines, triggers, required steps and run history |
| [Forge identity and delivery](docs/specs/delivery.md) | Agent attribution, credential registry and configurable workflows |
| [Trust and operations](docs/specs/trust.md) | Project permissions, isolation, credentials, approvals and publishing |

Run `python3 tools/check_docs.py` from the repository root to check documentation links, decision records and the [example vault](examples/vault/review.md). With ripgrep installed, the check also exercises both sample searches. See [open questions](docs/questions.md) for the next design session.
