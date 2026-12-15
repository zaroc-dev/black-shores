# Project execution environments

Proposed trial for the first Ubuntu worker. [ADR-0005](../adr/0005-profiles.md) establishes the separation between environments and isolation. [ADR-0014](../adr/0014-project-shells.md) proposes the first implementation to evaluate.

## E7 · What a task sees

A project selects its existing flake and a shell, usually the default. A project with multiple toolchains can select a named shell such as frontend. Projects without a flake can use a pinned, operator-maintained fallback. A document task can work in a scratch directory with no repository. Do not silently add files to a project or update its lock.

For a frontend task the agent starts in its assigned checkout and runs ordinary commands such as `pnpm test`. The worker prepares tools, workspace, private home, scratch storage, limits and preview routing. A retry or follow-up can reuse a saved checkout under a fresh lease. Concurrent writers get separate checkouts. Shell variables and background processes do not need to survive across attempts.

## E8 · Execution boundary

1. Resolve the authorized checkout, shell name, flake and lock digests, host system and policy version. Evaluate and realize inputs in a restricted provisioning step. Treat a changed flake, inputs or lock as a new environment. Refuse an unavailable pin with a visible error.
2. Start a worker-controlled sandbox before evaluating shell initialization commands. A repository can supply a shell hook. Never source project scripts or generated shell code in the host supervisor. Keep the host Nix daemon socket, provider login, SSH agent, personal home and other checkouts outside the task. Expose required store paths read-only.
3. Keep the authenticated runtime adapter separate from task code. Check that every filesystem, Git and shell operation actually uses the restricted execution path. A CLI that can issue arbitrary commands on the host fails this trial. Do not rely on prompt instructions for confinement.
4. Keep a task environment alive for multiple commands when needed. Give dependency fetching and preview access explicit policies. Test an authenticated route to a single registered service with unrestricted outbound network access disabled. Capture the immutable review inputs before handing off to the [independent preview service](previews.md).
5. On cancellation or lease loss, stop the entire task process group, revoke task-owned routes, retain required output and discard scratch data. Verify resource limits separately from filesystem isolation.

## E9 · Trial and decision criteria

Use synthetic projects and dummy credentials. Run the same fixture on the Ubuntu worker and eventually NixOS. Record the kernel and user namespace restrictions, adapter version, cold and warm startup times, disk usage and cleanup result. Never weaken a host policy automatically.

- Launch two simultaneous checkouts with different shell selections. Verify the expected tool versions, Git status, ordinary test commands and an interactive prompt. Confirm each shell hook writes a marker only inside its own task.
- Attempt to access dummy host credentials, the other checkout, a host-only service and the host daemon socket. All must fail. Confirm that file tools and subprocesses have the same limits.
- Start a local web app, make an edit, verify live reload through the preview gateway and stop the run. Confirm no orphan process or usable stale route remains.
- Change the lock and test a missing dependency. Confirm the worker neither rewrites project configuration nor silently falls back to unrestricted execution.
- Try Nixpak wrapping a stable launcher with runtime paths. If direct Bubblewrap is needed, measure the same behavior and document the extra policy code. If neither meets the boundary, restrict the worker to trusted fixtures and revisit a VM backend.

## References

The [Nix develop manual](https://nix.dev/manual/nix/stable/command-ref/new-cli/nix3-develop) describes default and named shell selection. [Nix shell initialization](https://github.com/NixOS/nix/blob/master/src/nix/develop.cc) includes hook execution. [Nixpak](https://github.com/nixpak/nixpak) documents executable wrapping and runtime bind paths. [Bubblewrap](https://github.com/containers/bubblewrap#sandbox-security) explains the caller's responsibility for sandbox policy.
