# Black Shores

A self-hosted workspace for assigning work to agents and reviewing what they produce. A project can be a repository, a university module, a trip or a design for a 3D printer. You own the priorities and decide what ships.

**Design phase.** This repository contains the product specification, architecture decisions, logical data model and implementation briefs. There is no runnable application yet.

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
