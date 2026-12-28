# Black Shores

A self-hosted workspace for assigning work to agents and reviewing what they produce. A project can be a repository, a university module, a trip or a design for a 3D printer. You own the priorities and decide what ships.

**Persistent prototype.** The SvelteKit UI uses the Axum API and PostgreSQL for projects, epics, the board, issues, artifacts, immutable revisions and reviews. Work survives browser refreshes and API restarts. The owner signs in with a password; sessions are stored server-side. A real installation starts empty. Home conversations persist and are delivered to an existing coordinator (Hermes Agent) when one is configured. A registered worker can lease queued runs through a fenced protocol, but only the deterministic fake adapter executes; real agent adapters stay disabled until the isolation trial passes. Forges, remote hosts, schedulers and external accounts are not connected yet.

For local development and tests, `tools/dev` runs with deterministic fixtures (`BS_FIXTURES=demo`): example projects, a demo specialist that produces trusted HTML and Markdown outputs without calling a model, and fixture conversations and decisions. Set `BS_COORDINATOR=fake` to try sending with a deterministic test coordinator, clearly labelled as not live. Fixture mode also uses a loopback owner stub instead of sign-in (`BS_AUTH_MODE=local_test_stub`). Deployments never enable either; see [deployment](docs/deploy.md).

The standalone demo and `?demo=1` use a separate browser-storage simulation. They illustrate later features as well as the first prototype; they are not connected to the database.

## Run locally

From the repository root on Linux with Nix flakes enabled, run

```sh
nix develop
npm --prefix apps/web ci
tools/dev
```

Open the loopback address Vite prints. Startup waits for the API's actual bind address and a successful readiness check before launching the UI. A failed API startup stops the command rather than leaving a disconnected UI running. Ctrl+C or SIGTERM stops this run's web process and API; PostgreSQL remains running. Run `tools/dev stop` to stop PostgreSQL. `tools/dev migrate` starts the database and applies migrations without launching the UI. With the API stopped, `tools/dev reset` moves the development cluster to a timestamped backup and creates a new one. State lives under the ignored `.local/` directory. PostgreSQL uses a private Unix socket.

The API defaults to `127.0.0.1:3210`. Set `BS_ADDR` to another numeric loopback address; the UI proxy follows it. `BS_ADDR=127.0.0.1:0 tools/dev` allocates a free API port and passes the resolved address to Vite. Running Vite separately requires a concrete, nonzero API port. Set `BS_WEB_PORT` to choose a fixed web port (startup fails if it is occupied), and use an absolute `BS_STATE_DIR` to keep an isolated development database outside `.local/`.

An explicit `BS_STATE_DIR` also prepares a web-source snapshot under `<state>/web`, with its own Vite cache and SvelteKit generated files; installed dependency packages are linked from the checkout. Isolated snapshots do not hot-reload edits made in the original checkout. Normal `tools/dev` uses the checkout's live sources. The browser and startup tests use isolated databases, web state and free ports, so they can run while `tools/dev` is up without bypassing Vite's process locks.

If Nix reports that `nix-command` or `flakes` is disabled, use `nix --extra-experimental-features 'nix-command flakes' develop` instead of `nix develop`; no global Nix configuration change is required.

For the browser-storage demo without the API, use `npm --prefix apps/web run dev` after installing the dependencies and open the printed address with `?demo=1`. For a portable copy, run `npm --prefix apps/web run demo` and open `.local/demo/demo.html` in a browser. The file embeds the UI, icons and font. File and development origins have separate browser storage. Settings → Reset prototype clears only the browser-storage demo, not PostgreSQL. Use sample information only.

In development, the API uses a loopback owner stub. Keep the web server and API bound to loopback; do not use Vite's `--host 0.0.0.0`. To reach an installation from another computer, deploy it behind a reverse proxy with authentication required, as described in [deployment](docs/deploy.md).

## Try the persistent prototype

With `tools/dev` (fixture mode):

- Home shows recent artifacts and fixture conversations and decisions. Until a coordinator is connected under Integrations (or with `BS_COORDINATOR`), Shorekeeper is not connected and the composer is disabled; manual board and review actions remain usable. The same page issues the coordinator's Black Shores token.
- Open Atlas, expand **1/2 subissues**, and filter by Blocked. The matching child stays visible in its parent's column.
- Create an issue, set its priority, authorize it into Todo, and assign **Demo specialist** to start a fixture run. Refresh the browser while it runs; the issue eventually enters In review.
- Open WEB-1, inspect Dashboard v1, and request changes with “Narrow the sidebar.” Reopen after the run finishes and compare v2 with v1. The original feedback and both retained revisions remain available.
- Accept v2: the issue stays In review. Choose **Complete issue** separately to move it to Done. Browse both revisions in Artifacts with **Show all revisions** enabled.
- Open Shopping report under Artifacts. This Markdown deliverable supports review and completion without Git metadata.
- In an issue's Overview, choose **Edit scope** to change its title, description or acceptance criteria. Saving creates a new immutable scope and returns the issue to Backlog; an earlier accepted revision stays in history but no longer completes it. Choose **Edit prerequisites** to require other issues in the same project. Authorizing, starting, requesting changes and completing wait until every prerequisite is Done. Both are locked during a run and in archived projects. Nothing starts automatically.

To run the separate fixture worker, register a worker under the API (`POST /api/workers`), save the token to a file with mode 600 and start `cargo run -p black-shores-worker` with `BS_WORKER_SERVER=http://127.0.0.1:3210`, `BS_WORKER_TOKEN_FILE` and `BS_WORKER_STATE_DIR` set. Assign a non-fixture profile to queue a run. See [worker process](docs/api.md#worker-process).

See the [local API contract](docs/api.md) for available operations and error responses. Real model execution, live coordinator chat, forge delivery, host control, knowledge/skills services and scheduled automations are not connected in this slice.

## Try the browser-storage demo

The standalone demo and `?demo=1` include simulated later-stage interactions:

- Ask “What is blocked?” on Home. Continue in a thread, return Home and enter `/new`. Browse earlier conversations under Shorekeeper → History.
- Open the navigation menu and choose Atlas. Expand **1/2 subissues** under WEB-12. Filter by Echo to see the blocked child in its parent’s column. Open its decision, inspect the discussion and return to it.
- Drag WEB-17 into Todo to authorize and queue it. Move it into In progress to start the sample run. The card locks until the run stops or submits a result. The ellipsis menu also supports moving cards.
- Open **Dashboard preview** on Home or WEB-1 in Atlas. Select the sidebar, request a narrower layout and send feedback. Choose **Start next iteration**, then **Submit sample result**. Compare revisions, accept v2 and complete the issue separately. Select Show all revisions in the single-column Artifacts feed to see both versions. The dashboard is a trusted local component with two sample layouts.
- Inspect the shopping report, approve edited skill wording, browse an agent’s Learnings, search Knowledge for “Freigabe” or run a sample automation. Infrastructure and policy screens illustrate intended controls. All effects are simulated, including wake approval. Attachments record the selected filename only.

## Checks

Inside the development shell, run `tools/check` after installing web dependencies. It runs the documentation check, Rust formatting and Clippy, Rust unit tests, a PostgreSQL test on a fresh isolated cluster, startup/proxy/shutdown integration tests, the fail-closed isolation trial harness tests, web formatting, type checks, both builds and browser tests. Use `CHROME_BIN` to select a Chromium executable. By default the script looks for Google Chrome and otherwise uses Playwright’s installed Chromium. If no browser is installed, run `npm --prefix apps/web exec playwright install chromium` before the checks. Run `cargo fmt` and `npm --prefix apps/web run format` to format sources. The database test can also run separately with `tools/test-db`; startup tests run with `python3 tools/test_startup.py`. The isolation trial tests run with `python3 tools/test_trial_isolation.py`; see the [environment trial](docs/specs/environments.md#first-executable-trial-slice-pc-06) and the [Ubuntu worker isolation setup and rollback guide](docs/worker-isolation-setup.md).

The [build plan](docs/build-plan.md) describes the path to real workers and external adapters. Slice 1 has a PostgreSQL-backed fixture flow; its browser exit test covers an API restart between feedback and review, retained revisions, explicit completion, stale tabs and duplicate submissions. Later slices remain targets.

## Interface components

The web UI uses [shadcn-svelte](https://shadcn-svelte.com) components (bits-ui and Tailwind CSS 4) copied into `apps/web/src/lib/components/ui`, where they can be edited like any other source. App-specific building blocks such as `ListRow`, `PageTabs`, `Notice` and `ServerSelect` live next to them in `src/lib/components`. Shared code is imported through the `#lib/*` subpath import with explicit file extensions, for example `#lib/components/ui/button/index.ts`. Add further components with `tools/ui-add <name>…`, which needs network access and leaves dependency pins for you to set.

Colours come from tonal scales in `src/lib/theme.css`: neutral, mauve and ocean, derived from the brand colours `#DDE3E5`, `#ADA7AC`, `#47484C`, `#223865` and `#5C8FB5`, plus green, amber, violet and red for status. Steps share an OKLCH lightness across hues. Components use the semantic tokens (`bg-card`, `text-muted-foreground`, `bg-primary`, `bg-warning-subtle` and so on) rather than raw colours, and the text pairs meet WCAG AA. The interface is dark. A light token set exists under `data-theme="light"`, but no screen offers it yet and it has not been reviewed.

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
