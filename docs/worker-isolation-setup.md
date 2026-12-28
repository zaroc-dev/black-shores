# Worker isolation setup and rollback (Ubuntu + standalone Nix)

Owner-reviewed host procedure for the [PC-06 project-shell isolation trial](specs/environments.md#first-executable-trial-slice-pc-06) ([ADR-0014](adr/0014-project-shells.md), [T2](specs/trust.md#t2--worker-and-preview-boundaries)).

## Pending owner risk acceptance (blocks setup)

**Do not install the AppArmor profile until the owner explicitly records risk acceptance in [open questions](questions.md).** No owner consent is assumed.

- **Not worker-only (`flags=(unconfined)` on a general launcher):** attaching `flags=(unconfined)` with `userns,` to `/usr/bin/bwrap` grants user namespace creation to **every local caller** able to execute `/usr/bin/bwrap` and to **inherited programs** launched through `/usr/bin/bwrap` (unless that caller passes `--disable-userns`—as Black Shores' worker does for sandboxed tasks—or the child transitions to another AppArmor profile).
- **What stays restricted:** direct unconfined processes that do not invoke `/usr/bin/bwrap` still hit `kernel.apparmor_restrict_unprivileged_userns=1`, which remains enabled globally.
- **If this host-wide `/usr/bin/bwrap` trade-off is unacceptable:** stop here, do not install the profile, keep untrusted execution disabled, and select an alternative (such as a per-task VM backend or a stricter host confinement mechanism).

## Owner direction and scope

- **Primary path first:** evaluate direct Bubblewrap from the pinned, non-setuid distribution path `/usr/bin/bwrap` with an exact-path AppArmor profile on the Ubuntu homeserver running standalone Nix (blocked on explicit owner risk acceptance above).
- **NixOS parity retained later:** NixOS does not gate unprivileged user namespaces behind Ubuntu's `unprivileged_userns` AppArmor profile; the same `python3 tools/trial_isolation.py --require-sandbox` trial verifies direct Bubblewrap parity on NixOS later.
- **Fallback preserved:** if the owner declines the `/usr/bin/bwrap` AppArmor risk or direct Bubblewrap fails any live confinement gate, keep untrusted execution disabled and fall back to a per-task VM backend.
- **Gate discipline:** installing this profile unblocks the live PC-06 synthetic smoke trial only. It does **not** unlock untrusted or production execution; all remaining E7–E9 gates still apply.

## Non-negotiable security invariants

- **Keep `kernel.apparmor_restrict_unprivileged_userns=1` enabled globally.** Never write a sysctl override that weakens user namespace restrictions for unconfined processes.
- **Keep `/usr/bin/bwrap` pinned and non-setuid (`0755 root:root`).** Never set the setuid bit on Bubblewrap (`tools/trial_isolation.py` refuses setuid `bwrap` and fails closed on `PATH` shadowing or unpinned `bwrap` binaries, and setuid breaks `--disable-userns`).
- **Keep the AppArmor profile exact-path only and refuse overwrites.** Target `/usr/bin/bwrap` only—never use wildcards (`*`, `**`) or `/nix/store/**` globs—and stop if any existing `/usr/bin/bwrap` profile (even without `userns,`) or `/etc/apparmor.d/black-shores-bwrap` file already exists.
- **Standalone Nix supplies tools, not isolation (entire `/nix/store` read-only in current trial).** The current PC-06 trial mounts the **entire host `/nix/store` directory read-only** (`--ro-bind /nix/store /nix/store`, alongside read-only `/usr`, `/bin`, `/sbin`, `/lib`, `/lib64`) while keeping `/nix/var/nix/daemon-socket/socket`, host PostgreSQL sockets, SSH agent sockets, and personal home directories outside the task. Because `/nix/store` is world-readable by design and mounted in full read-only, never place secrets in `/nix/store`; per-closure store narrowing is a potential later hardening step, not enforced by the current trial.

## Proposed owner-reviewed profile

The repository ships the proposed profile template at [examples/apparmor/black-shores-bwrap](../examples/apparmor/black-shores-bwrap):

```apparmor
abi <abi/4.0>,
include <tunables/global>

profile black-shores-bwrap /usr/bin/bwrap flags=(unconfined) {
  userns,

  # Site-specific additions and overrides. See /etc/apparmor.d/local/README for details.
  include if exists <local/black-shores-bwrap>
}
```

This mirrors Ubuntu 24.04's shipped `flags=(unconfined)` `userns,` profiles (such as `/usr/bin/flatpak`, `/usr/bin/crun`, and `/usr/bin/buildah`). Because `/usr/bin/bwrap` is a general-purpose launcher and `flags=(unconfined)` does not confine callers or inherited children, this grant is **not worker-only**: every local caller of `/usr/bin/bwrap` and inherited programs launched through it (unless the caller passes `--disable-userns` or transitions profiles) gain user namespace creation, while direct unconfined processes that do not invoke `/usr/bin/bwrap` remain restricted under `/etc/apparmor.d/unprivileged_userns`. Inside each sandboxed task, Black Shores passes `--disable-userns`, `--cap-drop ALL`, `--unshare-user`, `--unshare-pid`, `--unshare-ipc`, `--unshare-uts`, `--unshare-net`, `--die-with-parent`, `--new-session`, and `--clearenv`.

## Preflight checks (read-only, no sudo)

Run from the repository root before making any host change:

```bash
# 1. Confirm Ubuntu userns restriction is active (expected: 1)
cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns

# 2. Confirm /usr/bin/bwrap is installed, non-setuid (expected: 755 root:root), and not shadowed in PATH
stat -c '%a %U:%G %n' /usr/bin/bwrap
realpath /usr/bin/bwrap
command -v bwrap
/usr/bin/bwrap --version

# 3. Broad recursive literal search for ANY reference to bwrap across /etc/apparmor.d/
#    (catches profiles EVEN WITHOUT userns,, plus brace paths like {/usr,}/bin/bwrap,
#    variable paths like @{bin}/bwrap, and black-shores-bwrap).
#    grep exit codes: 0 = matches found (review every match manually), 1 = no matches, >=2 = inspection error (STOP).
rc=0
grep -rnF -- 'bwrap' /etc/apparmor.d/ || rc=$?
if [ "$rc" -eq 0 ]; then
  echo "REVIEW: inspect every match above (including brace and @{...} variable paths); STOP on any conflict."
elif [ "$rc" -eq 1 ]; then
  echo "OK: no literal bwrap references found in /etc/apparmor.d/"
else
  echo "STOP: inspection error (exit $rc) while scanning /etc/apparmor.d/; do not proceed."
fi
test ! -e /etc/apparmor.d/black-shores-bwrap && test ! -L /etc/apparmor.d/black-shores-bwrap \
  && echo "OK: target path is free" \
  || echo "STOP: target path already exists (or is a symlink); refuse overwrite"

# 4. Validate profile syntax without loading into the kernel
/usr/sbin/apparmor_parser -Q --skip-cache -I /etc/apparmor.d examples/apparmor/black-shores-bwrap

# 5. Record baseline fail-closed trial status before installation (expected: blocked, exit 2)
python3 tools/trial_isolation.py --format text --require-sandbox
```

**Stop on any conflict or inspection error:** manually review every match returned by step 3—including profiles without a `userns,` rule, brace-expanded attachments (such as `{/usr,}/bin/bwrap`), AppArmor variable paths (such as `@{bin}/bwrap` or `@{...}` tunables), and any `black-shores-bwrap` entry. If step 3 finds any conflicting profile, encounters any inspection error (such as unreadable files under `/etc/apparmor.d/`), or finds an existing `/etc/apparmor.d/black-shores-bwrap` path (including a dangling symlink), **stop and refuse to overwrite**.

If `/usr/bin/bwrap` is missing on the target Ubuntu worker, install the distribution package first (owner action):

```bash
sudo apt-get update && sudo apt-get install -y bubblewrap
stat -c '%a %U:%G %n' /usr/bin/bwrap
```

## Owner-reviewed setup (only after risk acceptance and clean preflight)

Proceed **only after**:

1. The owner explicitly accepts the host-wide `/usr/bin/bwrap` `flags=(unconfined)` `userns,` risk in [open questions](questions.md).
2. Preflight step 3 completes with no inspection errors, manual review confirms zero conflicting `bwrap` profiles (including brace or variable attachments) in `/etc/apparmor.d/`, and `/etc/apparmor.d/black-shores-bwrap` does not exist (including as a dangling symlink).
3. The owner has inspected [examples/apparmor/black-shores-bwrap](../examples/apparmor/black-shores-bwrap).

```bash
# Refuse to overwrite an existing target path (including dangling symlinks);
# chain all three steps with && so a failed guard prevents both install and reload.
test ! -e /etc/apparmor.d/black-shores-bwrap \
  && test ! -L /etc/apparmor.d/black-shores-bwrap \
  && sudo install -m 0644 -o root -g root examples/apparmor/black-shores-bwrap /etc/apparmor.d/black-shores-bwrap \
  && sudo apparmor_parser -r /etc/apparmor.d/black-shores-bwrap
```

## Post-setup verification

```bash
# 1. Global userns restriction is still intact (expected: 1)
cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns

# 2. Direct unconfined processes are still restricted (expected: Operation not permitted)
unshare --user --map-root-user true

# 3. Profile is loaded in AppArmor
sudo aa-status | grep black-shores-bwrap

# 4. Live direct Bubblewrap confinement smoke passes with synthetic fixtures only (expected: exit 0)
python3 tools/trial_isolation.py --format text --require-sandbox
```

Expect `Slice status: confinement_smoke_passed_partial`, `Fail-closed: True`, `Production unlocked: False`, `Cleanup verified: True`, real `cold_ms` / `warm_ms` timings, and zero `OWNER_BLOCKER` items.

## Rollback

To remove the AppArmor grant and immediately return `/usr/bin/bwrap` to Ubuntu's default `unprivileged_userns` restriction:

```bash
sudo apparmor_parser -R /etc/apparmor.d/black-shores-bwrap
sudo rm -f /etc/apparmor.d/black-shores-bwrap
```

**Never remove `/etc/apparmor.d/local/black-shores-bwrap`.** Any owner-maintained local override file belongs to the host administrator and must be preserved (AppArmor does not load it once `/etc/apparmor.d/black-shores-bwrap` is removed).

Verify rollback succeeded:

```bash
# Global restriction remains active (expected: 1)
cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns

# Profile is no longer loaded (expected: no match)
sudo aa-status | grep black-shores-bwrap || true

# Trial returns to fail-closed blocked state (expected: exit 2)
python3 tools/trial_isolation.py --format text --require-sandbox
```

Optionally, to remove the package itself if no other tool on the host uses it: `sudo apt-get remove bubblewrap`.

## Standalone Nix and NixOS parity notes

- **Ubuntu with standalone Nix:** keep the host Nix daemon outside the sandbox (`/nix/var/nix/daemon-socket/socket` is verified absent inside tasks). Provisioning evaluates and realizes pinned flake devShells in a restricted worker step; the current PC-06 trial mounts the **entire `/nix/store` directory read-only** (`--ro-bind /nix/store /nix/store`) into Bubblewrap rather than narrowing to per-closure store paths, so secrets must never live in `/nix/store`.
- **NixOS parity later:** once the Ubuntu homeserver passes all E7–E9 gates, run `python3 tools/trial_isolation.py --require-sandbox` on a NixOS host (with direct Bubblewrap from nixpkgs; no Ubuntu AppArmor workaround required) to verify identical confinement, cleanup, and timing behavior.
