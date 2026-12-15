# ADR-0017 · Reuse the project's service definitions

Status: Proposed

## Context

A preview may need PostgreSQL, Redis and a mail sink alongside the application. Maintaining duplicate service definitions in Black Shores would allow the preview to drift from the development setup.

## Decision

Let the repository define the application, dependencies, initialization and readiness checks once. Trial devenv as an optional adapter. For a flake using devenv, use its existing dev shell and process definitions. For a standalone devenv project, use its existing configuration directly. A plain project can expose a start command without adopting devenv. Select one entry point per preview. Never combine competing service definitions implicitly.

Black Shores owns scheduling, per-preview isolation, routes, access, resource limits and cleanup. It records the selected entry point and resolved inputs. Do not copy package lists or service versions into project settings.

## Consequences

Verify the adapter under the [sandbox trial](../specs/environments.md) first. Check evaluation behavior and permission requirements before enabling it. Project startup must not require access to the host's Nix daemon or an interactive privilege prompt. Defer unsupported combinations with a clear diagnostic.

The upstream [flake guide](https://devenv.sh/guides/using-with-flakes/) shows how to define a dev shell with processes in a flake. The [process guide](https://devenv.sh/processes/) describes launching and attaching to process managers.
