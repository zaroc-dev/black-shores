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

## First executable trial slice (PC-06)

The reproducible local harness [trial_isolation.py](../../tools/trial_isolation.py) and its regression suite [test_trial_isolation.py](../../tools/test_trial_isolation.py) implement the first executable slice of E7–E9 using the Python standard library and synthetic temporary fixtures only. Run `python3 tools/trial_isolation.py` (or `python3 tools/trial_isolation.py --require-sandbox` to exit `2` when blocked) and `python3 tools/test_trial_isolation.py` from the repository root. The harness never modifies host policy, never installs packages, never opens external network connections or real sockets, never reads real host credentials, and never executes project hooks outside an active sandbox.

### What this slice probes

- **Host and namespace readiness:** records kernel telemetry via `platform.release()` and runs a bounded diagnostic `unshare --user --map-root-user --mount --pid --fork --ipc --uts --net` probe (no project hooks) to detect kernel or security-policy user-namespace restrictions without weakening host policy.
- **Backend availability:** checks Nixpak (`nixpak` / `nix --version` offline without fetching external flake inputs) and Bubblewrap (`bwrap --version` plus cold and warm bounded namespace startup probes using mandatory `--unshare-user --unshare-pid --unshare-ipc --unshare-uts --unshare-net --die-with-parent --new-session --clearenv`).
- **Bounded Bubblewrap confinement smoke test (when ready):** runs two simultaneous synthetic checkouts (`task-a` with `default` and `task-b` with `frontend`) strictly inside Bubblewrap, verifying that each synthetic `shell_hook.sh` writes its marker only inside its own workspace, dummy host credentials, a synthetic daemon-socket sentinel, the sibling checkout, a workspace symlink escape, and a synthetic parent environment secret are inaccessible, a read-only fixture mount rejects writes, the PID namespace hides the host supervisor, synthetic `flake.lock` digests stay unchanged, disk usage is recorded, and temporary fixtures are removed cleanly.
- **Fail-closed behavior:** when no backend can establish confinement, project hooks are refused (`hook_executed_outside_sandbox: false`), confinement smoke checks are reported as `skipped`, and untrusted execution stays locked (`production_unlocked: false`, `backend_selected: null`).

### Initial local trial result

Recorded locally with `python3 tools/trial_isolation.py` on `Linux 6.8.0-136-generic` (`x86_64`), with no host policy changes and temporary fixture cleanup verified:

- **Overall slice status:** `blocked` (`fail_closed: true`, `full_e7_e9_trial_complete: false`, `production_unlocked: false`, `backend_selected: null`).
- **Namespace diagnostic (`unshare`):** `blocked` (`write failed /proc/self/uid_map: Operation not permitted`), confirming host policy restricts unprivileged user namespace mapping here.
- **Bubblewrap (`bwrap`):** `unavailable` (`bwrap` not found in `PATH`); both simultaneous task confinement smoke checks remained `skipped` with zero unsandboxed hook execution.
- **Nixpak:** `blocked` offline (`nix (Nix) 2.36.1` present, no standalone `nixpak` executable and no pinned local Nixpak wrapper derivation available without external fetches).

### Remaining E7–E9 gates

No sandbox backend is selected and untrusted execution remains disabled (restricted to trusted fixtures) until all remaining gates pass:

1. **Live Bubblewrap confinement run on target Ubuntu worker:** run `python3 tools/trial_isolation.py --require-sandbox` on an Ubuntu host where Bubblewrap is installed and permitted by host policy (without weakening policy automatically) to record real cold/warm startup times and passing simultaneous confinement checks.
2. **Nixpak wrapper evaluation ([ADR-0014](../adr/0014-project-shells.md)):** evaluate a pinned local Nixpak wrapper around a stable worker launcher with dynamic checkout and scratch bind paths and compare it against direct Bubblewrap.
3. **Flake devShell provisioning boundary (E7, E8.1, E9):** test restricted flake evaluation and realization, named shell selection, `flake.lock` digest invalidation, and missing-dependency refusal without rewriting project files or falling back to unrestricted execution.
4. **Runtime adapter separation (E8.3):** verify authenticated agent CLIs stay outside task code and route every filesystem, Git, and shell operation through the confined path.
5. **Preview gateway and host-only service blocking (E8.4, E8.5, E9):** start a local web app with outbound network disabled, verify live reload through the authenticated preview gateway, confirm host-only services are unreachable, and verify no orphan processes or stale routes remain on stop.
6. **Resource limits, cancellation teardown and NixOS parity (E8.5, E9):** verify CPU, memory, and PID limits separately from filesystem isolation, test full task process-group termination on cancellation or lease loss, and repeat the trial on NixOS.

## References

The [Nix develop manual](https://nix.dev/manual/nix/stable/command-ref/new-cli/nix3-develop) describes default and named shell selection. [Nix shell initialization](https://github.com/NixOS/nix/blob/master/src/nix/develop.cc) includes hook execution. [Nixpak](https://github.com/nixpak/nixpak) documents executable wrapping and runtime bind paths. [Bubblewrap](https://github.com/containers/bubblewrap#sandbox-security) explains the caller's responsibility for sandbox policy.
