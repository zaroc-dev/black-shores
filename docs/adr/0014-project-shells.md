# ADR-0014 · Let the worker prepare a sandboxed project shell

Status: Proposed

## Context

The owner wants agents to run ordinary development commands using the same project tooling as a human. The Ubuntu homeserver worker also hosts private services and runs standalone Nix. A reproducible shell and a trustworthy execution boundary solve different problems. On Ubuntu 24.04, `kernel.apparmor_restrict_unprivileged_userns=1` requires an exact-path AppArmor `userns` grant for any unprivileged Bubblewrap-based sandbox; a stable distribution path (`/usr/bin/bwrap`) avoids mutable `/nix/store` paths or overly broad store globs. However, because `/usr/bin/bwrap` is a general launcher and `flags=(unconfined)` does not confine callers or inherited programs, that grant affects every local caller of `/usr/bin/bwrap` and inherited children (not only Black Shores workers) and requires explicit owner risk acceptance before host setup.

## Decision

Try a worker-managed Linux sandbox with a project-selected flake dev shell. Per owner direction, evaluate **direct Bubblewrap** from the pinned, non-setuid distribution path (`/usr/bin/bwrap`) with an exact-path AppArmor profile on the Ubuntu homeserver running standalone Nix first ([worker isolation setup](../worker-isolation-setup.md)), **subject to explicit pending owner risk acceptance** in [open questions](../questions.md) for the host-wide `/usr/bin/bwrap` `flags=(unconfined)` `userns,` trade-off (affecting every caller of `/usr/bin/bwrap` and inherited programs, not worker-only; direct non-`bwrap` unconfined processes remain under `kernel.apparmor_restrict_unprivileged_userns=1`). Supply a different checkout, private home and scratch directory per run, mount the **entire `/nix/store` read-only** in the current PC-06 trial (`--ro-bind /nix/store /nix/store`; per-closure narrowing deferred as possible later hardening, so secrets must never be stored in `/nix/store`), and keep the host Nix daemon socket outside the task. Retain **NixOS parity** testing for the same direct Bubblewrap boundary later. Keep sandbox policy under worker control and never require an agent to build an image or manage a container to start work. Defer Nixpak comparison behind direct Bubblewrap unless a wrapper is later needed.

## Consequences

The [environment trial](../specs/environments.md) must record explicit owner risk acceptance for the `/usr/bin/bwrap` AppArmor profile before host setup, then verify live Bubblewrap confinement, standalone-Nix flake provisioning, subscription runtime separation, preview access, resource limits, cleanup and later NixOS parity before this record is accepted. No sandbox backend is formally selected and untrusted execution remains disabled until those gates pass. Preserve a future VM backend if the owner declines the `/usr/bin/bwrap` AppArmor trade-off, if direct Bubblewrap fails any confinement requirement, or for workloads outside the tested boundary.
