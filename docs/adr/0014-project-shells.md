# ADR-0014 · Let the worker prepare a sandboxed project shell

Status: Proposed

## Context

The owner wants agents to run ordinary development commands using the same project tooling as a human. The Ubuntu worker also hosts private services. A reproducible shell and a trustworthy execution boundary solve different problems.

## Decision

Try a worker-managed Linux sandbox with a project-selected flake dev shell. Evaluate Nixpak around a stable worker launcher first. Supply a different checkout and scratch directory per run. Compare direct Bubblewrap with the same tests if the wrapper cannot handle dynamic mounts or preview lifetimes. Keep sandbox policy under worker control. Never require an agent to build an image or manage a container to start work.

## Consequences

The [environment trial](../specs/environments.md) must verify shell initialization, subscription runtime integration, preview access, isolation and cleanup on the actual worker. No sandbox backend has been selected. Preserve a future VM option for workloads outside the tested boundary.
