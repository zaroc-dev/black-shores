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

The reproducible harness [trial_isolation.py](../../tools/trial_isolation.py) and its regression suite [test_trial_isolation.py](../../tools/test_trial_isolation.py) implement the executable local slice of E7–E9 with the Python standard library and synthetic temporary fixtures. `tools/check` runs the suite. Run `python3 tools/trial_isolation.py` (`--format text` for a summary, `--require-sandbox` to exit `2` when blocked) from the repository root.

The harness never changes host policy, runs `sudo`, installs packages or contacts an external network. It reads only public user namespace sysctls, distribution identity and `/etc/apparmor.d/` profiles read-only. Its only listeners are a loopback TCP socket and a short-path Unix socket inside a private temporary directory. It tests real host secret paths for absence inside the sandbox and never reads them. It refuses setuid Bubblewrap, runs project hooks only inside an active sandbox and signals only processes in its own synthetic test session or tagged with the run's random token.

### What this slice probes

- **Host policy and AppArmor inspection (E9):** kernel release, distribution, `kernel.apparmor_restrict_unprivileged_userns`, `kernel.apparmor_restrict_unprivileged_unconfined`, `kernel.unprivileged_userns_clone`, `user.max_user_namespaces`, `/etc/apparmor.d/unprivileged_userns` and read-only inspection of `/etc/apparmor.d/` for exact-path vs overly broad wildcard Bubblewrap profiles. Ships the owner-reviewed profile template [black-shores-bwrap](../../examples/apparmor/black-shores-bwrap) and validates its syntax offline with `apparmor_parser -Q --skip-cache` when available.
- **Namespace and backend readiness:** a diagnostic `unshare` user/mount/pid/ipc/uts/net probe without project hooks, Nixpak offline status (deferred behind direct Bubblewrap per owner direction), and direct Bubblewrap safety/version/cold-warm startup probing. Refuses setuid `bwrap` fail-closed and enforces mandatory `--unshare-user --unshare-pid --unshare-ipc --unshare-uts --unshare-net --disable-userns --cap-drop ALL --hostname bs-<task> --die-with-parent --new-session --clearenv`.
- **Synthetic provisioning boundary (E7, E8.1, E9, runs locally offline):** verifies `default` and named `frontend` shell resolution, pinned fallback for non-flake projects, scratch-only document tasks, `flake.lock` digest invalidation and missing-shell/missing-pin refusal with zero project-file mutation and no fallback to unrestricted execution.
- **Resource limits and worker-driven process-group teardown (E8.5, runs locally separately from filesystem isolation):** verifies `os.killpg` cancels a synthetic task session and its tagged grandchild with zero surviving descendants and full scratch cleanup, verifies kernel `RLIMIT_FSIZE` and `RLIMIT_NOFILE` enforcement in a benign subprocess and records cgroup v2 / `systemd-run` availability read-only.
- **Confinement smoke, only inside active Bubblewrap:** two simultaneous checkouts (`task-a` with `default`, `task-b` with `frontend`) with distinct pinned tool shims inside `/ro-store`. Each hook writes its own marker, then tries to write into the sibling checkout, a synthetic host-private directory and the supervisor's trial root. The host scans for any landed write. Each task must fail to read a dummy host credential, the sibling checkout and a workspace symlink escape. It must fail to connect to a live host Unix socket standing in for a daemon socket and to a live loopback host-only service. The real host Nix daemon socket, PostgreSQL sockets, container sockets, SSH agent socket, personal home and runtime directory must not exist inside the task. A parent environment secret must be stripped, a read-only mount must reject writes, the hostname must match `bs-<task>`, effective capabilities must be zero, nested `CLONE_NEWUSER` must be blocked and the PID namespace must hide the supervisor. Each hook starts a tagged background process; the host fails the run and reaps it if it survives the task. Synthetic `flake.lock` digests must stay unchanged, disk usage is recorded and fixtures are removed. A probe that omits any check fails.
- **Fail-closed behavior and `OWNER_BLOCKER` reporting:** without a working backend, hooks are refused, smoke checks are `skipped`, structured `owner_blockers` point to [worker-isolation-setup.md](../worker-isolation-setup.md), and untrusted execution stays locked (`production_unlocked: false`, `backend_selected: null`). A timed-out task is reported as failed, then reaped and cleaned.

### Local trial result

Recorded on 2026-12-21 with `python3 tools/trial_isolation.py` (`pc06-isolation-trial-v3`) on the local Ubuntu host. No host policy changed and fixture cleanup was verified.

- **Host:** Ubuntu 24.04.4 LTS, Linux `6.8.0-136-generic`, `x86_64`, standalone Nix `2.36.1` (`/nix/store` and `/nix/var/nix/daemon-socket/socket` present).
- **Policy:** `apparmor_restrict_unprivileged_userns=1`, `apparmor_restrict_unprivileged_unconfined=0`, `unprivileged_userns_clone=1`, `max_user_namespaces=126858`. `/etc/apparmor.d/unprivileged_userns` is loaded; no AppArmor profile exists for `/usr/bin/bwrap`.
- **Namespace probe (`unshare`):** `blocked` (`write failed /proc/self/uid_map: Operation not permitted`), the expected consequence of `unprivileged_userns`.
- **Direct Bubblewrap (`bwrap`):** `blocked` (`bubblewrap 0.9.0-1ubuntu0.3` installed non-setuid `0755 root:root` at `/usr/bin/bwrap`, `cold_ms=1.36`, `warm_ms=null`, `bwrap: loopback: Failed RTM_NEWADDR: Operation not permitted`).
- **Nixpak:** `blocked` offline (deferred behind direct Bubblewrap per owner direction).
- **Synthetic provisioning boundary (E7/E8.1):** `pass` (distinct shells, lock digest invalidation, missing-pin refusal, zero project-file mutation, cleanup verified).
- **Resource limits & process-group teardown (E8.5):** `pass` (session + grandchild `SIGKILL` teardown with zero survivors, scratch cleanup, `RLIMIT_FSIZE` and `RLIMIT_NOFILE` enforced, cgroup v2 and `systemd-run` detected).
- **Shipped AppArmor template syntax:** `pass` (`apparmor_parser -Q --skip-cache -I /etc/apparmor.d examples/apparmor/black-shores-bwrap`, not loaded into kernel).
- **Overall:** `blocked`, fail-closed, both Bubblewrap confinement smoke tasks `skipped`, zero hooks executed outside confinement, active `OWNER_BLOCKER`: `bwrap_apparmor_profile_missing`.

### Decision evidence and owner direction

Nixpak generates a Bubblewrap invocation, so both candidates require unprivileged user namespaces with capabilities. A Nix store path changes with every update and a wildcard glob over `/nix/store/**` would grant `userns` to any store binary, whereas the distribution package gives a stable non-setuid path (`/usr/bin/bwrap`).

**Owner direction:** evaluate **direct Bubblewrap with an exact-path AppArmor profile on the Ubuntu homeserver with standalone Nix first**, retaining **NixOS parity later** and preserving a VM backend as fallback if the owner declines the AppArmor trade-off or direct Bubblewrap fails any confinement gate ([ADR-0014](../adr/0014-project-shells.md), [open questions](../questions.md)). Because `flags=(unconfined)` + `userns,` on the general `/usr/bin/bwrap` launcher affects every local caller and inherited program (not only Black Shores workers), host setup is **blocked pending explicit owner risk acceptance** in [open questions](../questions.md). The current trial mounts the entire host `/nix/store` read-only (`--ro-bind /nix/store /nix/store`) while keeping `/nix/var/nix/daemon-socket/socket` outside tasks.

Disabling `kernel.apparmor_restrict_unprivileged_userns` globally, or making `/usr/bin/bwrap` setuid root, would weaken the host for every process and is rejected. Owner-reviewed installation, verification and rollback instructions live in [worker-isolation-setup.md](../worker-isolation-setup.md) using [black-shores-bwrap](../../examples/apparmor/black-shores-bwrap).

### Remaining E7–E9 gates

No backend is formally selected (`backend_selected: null`) and untrusted execution stays disabled (`production_unlocked: false`) until all of these pass:

1. **Owner risk acceptance and AppArmor setup (OWNER-WORKER):** explicitly record owner risk acceptance in [open questions](../questions.md) for the host-wide `/usr/bin/bwrap` `flags=(unconfined)` `userns,` grant (affecting all callers of `/usr/bin/bwrap` and inherited programs), confirm zero conflicting `/usr/bin/bwrap` profiles in `/etc/apparmor.d/`, and only then install [black-shores-bwrap](../../examples/apparmor/black-shores-bwrap) at `/etc/apparmor.d/black-shores-bwrap` per [worker-isolation-setup.md](../worker-isolation-setup.md) without overwriting existing files, keeping `kernel.apparmor_restrict_unprivileged_userns=1` and pinned non-setuid `/usr/bin/bwrap`.
2. **Live direct Bubblewrap confinement smoke on the Ubuntu homeserver:** `python3 tools/trial_isolation.py --require-sandbox` passes with real cold/warm timings and zero escape writes or surviving orphans.
3. **Live standalone-Nix flake provisioning boundary (E7, E8.1, E9):** restricted evaluation and realization with read-only `/nix/store` (the current trial binds the entire `/nix/store` read-only; per-closure narrowing is optional later hardening) without exposing `/nix/var/nix/daemon-socket/socket` to tasks, verified with named shell selection, lock digest invalidation and missing-dependency refusal without rewriting project files.
4. **Runtime adapter separation (E8.3):** agent CLIs stay outside task code and every file, Git and shell operation uses the confined Bubblewrap path.
5. **Preview gateway and services (E8.4, E9, [R6](previews.md#r6--supporting-services-trial)):** live reload through the authenticated gateway with outbound network disabled, the [ADR-0017](../adr/0017-preview-services.md) devenv and plain-start entry points, and no orphan process or stale route after stop.
6. **Cgroup resource limits and NixOS parity (E8.5, E9):** cgroup-backed CPU, memory and PID limits under live worker execution and a repeat run of `tools/trial_isolation.py --require-sandbox` on NixOS.

## Worker gate (PC-07)

The server-side lease protocol is in place ([Leased workers](../api.md#leased-workers-pc-07)). Real adapters can register, but the server refuses every claim with `isolation_unverified` until this trial selects a backend. Only the deterministic fake adapter over trusted synthetic fixtures runs, so no agent or task-supplied command executes on a host yet.

The worker process (`apps/worker`) launches tasks through a `Launcher` interface. Its only implementation runs the compiled-in fixture scripts with a cleared environment and its own process group, and refuses real adapters with `isolation_unverified`. The trial's sandbox launcher plugs in there. Without a PID namespace, a background descendant can outlive a crashed worker until the worker restarts and stops it.

## References

The [Nix develop manual](https://nix.dev/manual/nix/stable/command-ref/new-cli/nix3-develop) describes default and named shell selection. [Nix shell initialization](https://github.com/NixOS/nix/blob/master/src/nix/develop.cc) includes hook execution. [Nixpak](https://github.com/nixpak/nixpak) documents executable wrapping and runtime bind paths. [Bubblewrap](https://github.com/containers/bubblewrap#sandbox-security) explains the caller's responsibility for sandbox policy.
