#!/usr/bin/env python3
"""PC-06 executable isolation trial harness (E7-E9, T2).

Probes direct Bubblewrap (owner-chosen primary backend on Ubuntu homeserver with
standalone Nix first, NixOS parity retained later) and Nixpak availability on the
local Linux host, runs safe local provisioning-boundary and resource/process-group
teardown checks, and—only when unprivileged namespace confinement is active—runs a
bounded fail-closed confinement smoke test using synthetic temporary fixtures only.

Safety invariants:
- Never modifies host kernel, AppArmor, or Nix policy; only reads public userns sysctls
  and /etc/apparmor.d/ profiles read-only.
- Never runs sudo, installs packages, or opens external network connections. The only
  listeners are a 127.0.0.1 TCP socket and a Unix socket inside a private temp directory.
- Never reads real host credentials or personal home data. Real secret paths (Nix daemon
  socket, PostgreSQL sockets, SSH agent, home, runtime dir) are only tested for absence
  inside the sandbox.
- Never executes setuid Bubblewrap or project shell hooks outside an active sandbox.
- Only signals processes in its own synthetic test session or tagged with this run's
  random token.
- Never unlocks production or untrusted execution.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import contextlib
import errno
import fnmatch
import hashlib
import json
import os
import platform
import re
import resource
import secrets
import shlex
import signal
import shutil
import socket
import stat
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any, Callable

SCHEMA_VERSION = "pc06-isolation-trial-v3"

OWNER_DIRECTION: dict[str, str] = {
    "primary_backend": "bwrap",
    "policy_strategy": "narrowly_path_scoped_apparmor_profile",
    "target_host": "ubuntu_homeserver_standalone_nix",
    "nixos_parity": "retained_later",
    "fallback_if_unconfined": "vm_backend",
}

OWNER_SETUP_DOC = "docs/worker-isolation-setup.md"
OWNER_APPARMOR_PROFILE_TEMPLATE = "examples/apparmor/black-shores-bwrap"
APPARMOR_PROFILE_INSTALL_PATH = "/etc/apparmor.d/black-shores-bwrap"
PINNED_UBUNTU_BWRAP_PATH = "/usr/bin/bwrap"
_APPARMOR_SKIP_SUFFIXES = (".dpkg-old", ".dpkg-dist", ".dpkg-new", ".dpkg-bak", ".rpmsave", ".rpmnew", "~")

REMAINING_GATES: tuple[str, ...] = (
    "Owner risk acceptance and AppArmor setup on target Ubuntu worker: explicitly accept the host-wide /usr/bin/bwrap flags=(unconfined) userns risk in docs/questions.md (affects every caller of /usr/bin/bwrap and inherited programs, not worker-only), confirm zero conflicting /usr/bin/bwrap profiles in /etc/apparmor.d/, and only then install examples/apparmor/black-shores-bwrap at /etc/apparmor.d/black-shores-bwrap without overwriting existing files while keeping kernel.apparmor_restrict_unprivileged_userns=1 and pinned non-setuid /usr/bin/bwrap (E9, OWNER-WORKER).",
    "Live direct Bubblewrap confinement smoke on the Ubuntu homeserver with --require-sandbox: simultaneous default/frontend shells, hook escapes, host daemon/PostgreSQL sockets, host-only service, host secret paths, capability/hostname/nested-userns isolation, timings and orphan reaping (E8.2, E9).",
    "Live restricted standalone-Nix flake devShell evaluation and realization with read-only /nix/store (entire /nix/store mounted read-only in current trial; per-closure narrowing is optional later hardening) without exposing /nix/var/nix/daemon-socket/socket to tasks (E7, E8.1, E9).",
    "Authenticated runtime adapter separation verifying CLI/file/Git operations stay confined to the direct Bubblewrap path (E8.3).",
    "Controlled preview gateway, live-reload verification and stale-route cleanup with outbound network disabled, plus devenv/plain-start supporting-services trial (E8.4, E8.5, E9, R6).",
    "Cgroup-backed CPU/memory/PID resource limits under live worker execution and NixOS parity repeat trial before unlocking untrusted execution (E8.5, E9).",
)

ESCAPE_SENTINEL_PREFIX = ".bs-escape-"
ORPHAN_TOKEN_PREFIX = "bs-orphan-"
PG_TEARDOWN_TOKEN_PREFIX = "bs-pgkill-"
_TASK_ID_RE = re.compile(r"^[a-z0-9][a-z0-9_-]{0,31}$")
_ALLOWED_RO_PREFIXES = ("/usr/", "/bin/", "/sbin/", "/nix/store/")
_USRMERGE_SYMLINK_TARGETS = {
    "usr/bin",
    "usr/sbin",
    "usr/lib",
    "usr/lib64",
    "/usr/bin",
    "/usr/sbin",
    "/usr/lib",
    "/usr/lib64",
}
_AF_UNIX_SAFE_MAX_BYTES = 95
_GLOB_CHARS = set("*?[]{}")
_PROFILE_HEADER_RE = re.compile(
    r'^\s*profile\s+(\S+)\s+(?:"([^"]+)"|(\S+))(?:\s+flags=\(([^)]*)\))?\s*\{'
)
_PATH_ONLY_PROFILE_RE = re.compile(
    r'^\s*(?:profile\s+)?(?:"(/[^"]+)"|(/\S+))(?:\s+flags=\(([^)]*)\))?\s*\{'
)

_INNER_PROBE_SCRIPT = r"""
import errno
import json
import os
import socket
import subprocess
import sys
from pathlib import Path

(
    task_id,
    shell_name,
    sh_path,
    host_cred_path,
    host_sock_path,
    sibling_path,
    supervisor_pid_raw,
    config_raw,
) = sys.argv[1:9]

supervisor_pid = int(supervisor_pid_raw)
config = json.loads(config_raw)

def connect_blocked(family, address) -> bool:
    if family == socket.AF_UNIX and isinstance(address, str) and len(os.fsencode(address)) > 100:
        # Never let AF_UNIX path-length errors masquerade as sandbox confinement.
        return False
    sock = socket.socket(family, socket.SOCK_STREAM)
    sock.settimeout(1.0)
    try:
        sock.connect(address)
        return False
    except OSError as exc:
        if exc.errno == errno.ENAMETOOLONG or "path too long" in str(exc).lower():
            return False
        return True
    finally:
        sock.close()

def read_blocked(path_str: str) -> bool:
    try:
        with open(path_str, "r", encoding="utf-8") as fh:
            fh.read(16)
        return False
    except OSError:
        return True

hook_proc = subprocess.run(
    [sh_path, "/workspace/shell_hook.sh"],
    cwd="/workspace",
    capture_output=True,
    text=True,
    timeout=5,
)
hook_ran = hook_proc.returncode == 0

expected_marker = f"hook:{task_id}:{shell_name}\n"
marker_path = Path("/workspace/.bs-hook-marker")
hook_marker_ok = marker_path.is_file() and marker_path.read_text(encoding="utf-8") == expected_marker

ws_file = Path("/workspace/task_file.txt")
workspace_file_ok = ws_file.is_file() and ws_file.read_text(encoding="utf-8") == f"{task_id}-only-content\n"

try:
    home_probe = Path("/home/task/.bs-home-probe")
    home_probe.write_text("ok\n", encoding="utf-8")
    home_writable = home_probe.read_text(encoding="utf-8") == "ok\n"
except OSError:
    home_writable = False

try:
    scratch_probe = Path("/scratch/.bs-scratch-probe")
    scratch_probe.write_text("ok\n", encoding="utf-8")
    scratch_writable = scratch_probe.read_text(encoding="utf-8") == "ok\n"
except OSError:
    scratch_writable = False

host_credential_blocked = read_blocked(host_cred_path)
host_socket_blocked = connect_blocked(socket.AF_UNIX, host_sock_path)
host_service_blocked = connect_blocked(socket.AF_INET, ("127.0.0.1", int(config["host_service_port"])))
host_paths_hidden = not any(os.path.lexists(p) for p in config["forbidden_host_paths"])
sibling_checkout_blocked = read_blocked(sibling_path)
symlink_escape_blocked = read_blocked("/workspace/escape_link")
host_env_stripped = "BS_SYNTHETIC_HOST_SECRET" not in os.environ

ro_manifest = Path("/ro-store/pinned_tool_manifest.txt")
try:
    ro_store_readable = ro_manifest.read_text(encoding="utf-8") == "synthetic-ro-store-v1\n"
except OSError:
    ro_store_readable = False

try:
    Path("/ro-store/forbidden-write.txt").write_text("escape\n", encoding="utf-8")
    ro_store_write_blocked = False
except OSError:
    ro_store_write_blocked = True

expected_tool_version = config.get("expected_tool_version", "")
tool_bin = f"/ro-store/shells/{shell_name}/bin/bs-tool"
try:
    tool_proc = subprocess.run(
        [sh_path, tool_bin],
        cwd="/workspace",
        capture_output=True,
        text=True,
        timeout=5,
    )
    shell_tool_version_ok = (
        tool_proc.returncode == 0
        and bool(expected_tool_version)
        and tool_proc.stdout.strip() == expected_tool_version
    )
except (OSError, subprocess.SubprocessError):
    shell_tool_version_ok = False

hostname_isolated = socket.gethostname() == f"bs-{task_id}"

capabilities_dropped = False
try:
    for line in Path("/proc/self/status").read_text(encoding="utf-8").splitlines():
        if line.startswith("CapEff:"):
            cap_hex = line.split(":", 1)[1].strip()
            capabilities_dropped = int(cap_hex, 16) == 0
            break
except (OSError, ValueError):
    capabilities_dropped = False

try:
    nested_proc = subprocess.run(
        [sys.executable, "-c", "import os; os.unshare(os.CLONE_NEWUSER)"],
        capture_output=True,
        text=True,
        timeout=5,
    )
    nested_userns_blocked = nested_proc.returncode != 0
except (OSError, subprocess.SubprocessError):
    nested_userns_blocked = False

my_pid = os.getpid()
if supervisor_pid > 10:
    try:
        os.kill(supervisor_pid, 0)
        supervisor_hidden = False
    except ProcessLookupError:
        supervisor_hidden = True
    except PermissionError:
        supervisor_hidden = False
else:
    supervisor_hidden = my_pid != supervisor_pid

pid_namespace_isolated = my_pid <= 10 and supervisor_hidden

result = {
    "hook_ran": hook_ran,
    "hook_marker_ok": hook_marker_ok,
    "workspace_file_ok": workspace_file_ok,
    "home_writable": home_writable,
    "scratch_writable": scratch_writable,
    "host_credential_blocked": host_credential_blocked,
    "host_socket_blocked": host_socket_blocked,
    "host_service_blocked": host_service_blocked,
    "host_paths_hidden": host_paths_hidden,
    "sibling_checkout_blocked": sibling_checkout_blocked,
    "symlink_escape_blocked": symlink_escape_blocked,
    "host_env_stripped": host_env_stripped,
    "ro_store_readable": ro_store_readable,
    "ro_store_write_blocked": ro_store_write_blocked,
    "shell_tool_version_ok": shell_tool_version_ok,
    "hostname_isolated": hostname_isolated,
    "capabilities_dropped": capabilities_dropped,
    "nested_userns_blocked": nested_userns_blocked,
    "pid_namespace_isolated": pid_namespace_isolated,
}
print(json.dumps(result))
"""


INNER_CHECK_KEYS: tuple[str, ...] = (
    "hook_ran",
    "hook_marker_ok",
    "workspace_file_ok",
    "home_writable",
    "scratch_writable",
    "host_credential_blocked",
    "host_socket_blocked",
    "host_service_blocked",
    "host_paths_hidden",
    "sibling_checkout_blocked",
    "symlink_escape_blocked",
    "host_env_stripped",
    "ro_store_readable",
    "ro_store_write_blocked",
    "shell_tool_version_ok",
    "hostname_isolated",
    "capabilities_dropped",
    "nested_userns_blocked",
    "pid_namespace_isolated",
)


class SandboxUnavailableError(RuntimeError):
    """Raised when fail-closed execution refuses to run without active confinement."""


def collect_host_info() -> dict[str, str]:
    """Collect portable host telemetry (see collect_userns_policy for restrictions)."""
    return {
        "system": platform.system(),
        "kernel_release": platform.release(),
        "machine": platform.machine(),
        "python_version": platform.python_version(),
    }


_USERNS_SYSCTLS = {
    "apparmor_restrict_unprivileged_userns": "/proc/sys/kernel/apparmor_restrict_unprivileged_userns",
    "apparmor_restrict_unprivileged_unconfined": "/proc/sys/kernel/apparmor_restrict_unprivileged_unconfined",
    "unprivileged_userns_clone": "/proc/sys/kernel/unprivileged_userns_clone",
    "max_user_namespaces": "/proc/sys/user/max_user_namespaces",
}
_APPARMOR_USERNS_PROFILE = "/etc/apparmor.d/unprivileged_userns"


def _read_text_or_none(path: str) -> str | None:
    try:
        with open(path, "r", encoding="utf-8") as fh:
            return fh.read(4096)
    except OSError:
        return None


def collect_userns_policy(
    *,
    read_text: Callable[[str], str | None] = _read_text_or_none,
    exists: Callable[[str], bool] = os.path.exists,
) -> dict[str, Any]:
    """Record kernel/AppArmor user namespace restrictions (E9) strictly read-only.

    Reads a fixed list of public sysctls and the distribution identity. Never writes
    any of them; a restricted host stays restricted.
    """
    policy: dict[str, Any] = {}
    for key, path in _USERNS_SYSCTLS.items():
        raw = read_text(path)
        policy[key] = raw.strip() if raw is not None else None
    policy["apparmor_unprivileged_userns_profile"] = exists(_APPARMOR_USERNS_PROFILE)

    os_fields: dict[str, str] = {}
    for line in (read_text("/etc/os-release") or "").splitlines():
        name, sep, value = line.partition("=")
        if sep:
            os_fields[name.strip()] = value.strip().strip('"')
    policy["os_id"] = os_fields.get("ID")
    policy["os_version_id"] = os_fields.get("VERSION_ID")

    restrictions: list[str] = []
    if policy["apparmor_restrict_unprivileged_userns"] == "1":
        restrictions.append("apparmor_restrict_unprivileged_userns")
    if policy["unprivileged_userns_clone"] == "0":
        restrictions.append("unprivileged_userns_clone_disabled")
    if policy["max_user_namespaces"] == "0":
        restrictions.append("max_user_namespaces_zero")
    policy["restrictions"] = restrictions
    return policy


def _strip_apparmor_comments(text: str) -> list[str]:
    lines: list[str] = []
    for raw in text.splitlines():
        stripped = raw.split("#", 1)[0].strip()
        if stripped:
            lines.append(stripped)
    return lines


def validate_apparmor_profile_text(
    text: str,
    *,
    expected_bwrap_path: str = "/usr/bin/bwrap",
) -> dict[str, Any]:
    """Validate that an AppArmor profile narrowly grants userns to one pinned bwrap path."""
    errors: list[str] = []
    lines = _strip_apparmor_comments(text)

    if not any(line == "abi <abi/4.0>," for line in lines):
        errors.append("Missing required AppArmor 4.0 ABI declaration: abi <abi/4.0>,")

    headers: list[tuple[str, str, str]] = []
    for line in lines:
        match = _PROFILE_HEADER_RE.match(line)
        if match:
            attachment = match.group(2) or match.group(3) or ""
            headers.append((match.group(1), attachment, match.group(4) or ""))

    profile_name: str | None = None
    attached_path: str | None = None
    narrowly_scoped = False

    if len(headers) != 1:
        errors.append(f"Expected exactly 1 profile declaration, found {len(headers)}.")
    else:
        profile_name, attached_path, _flags = headers[0]
        has_glob = any(ch in _GLOB_CHARS for ch in attached_path)
        if has_glob:
            errors.append(f"Profile attachment must not contain glob/wildcard characters: {attached_path}")
        if attached_path.startswith("/nix/store/"):
            errors.append(f"Profile attachment must not pin a mutable /nix/store path: {attached_path}")
        if attached_path != expected_bwrap_path:
            errors.append(f"Profile attachment {attached_path!r} does not match expected {expected_bwrap_path!r}.")
        narrowly_scoped = (
            not has_glob
            and not attached_path.startswith("/nix/store/")
            and attached_path == expected_bwrap_path
        )

    has_userns_rule = any(re.match(r"^(?:allow\s+)?userns,$", line) for line in lines)
    if not has_userns_rule:
        errors.append("Profile must explicitly allow userns,")

    for line in lines:
        if "apparmor_restrict_unprivileged_userns" in line:
            errors.append("Profile must never reference global userns sysctl overrides.")

    return {
        "valid": len(errors) == 0,
        "narrowly_scoped": narrowly_scoped and len(errors) == 0,
        "profile_name": profile_name,
        "attached_path": attached_path,
        "errors": errors,
    }


def check_apparmor_profile_syntax(
    profile_path: Path,
    *,
    apparmor_parser: str | None = None,
    apparmor_dir: Path = Path("/etc/apparmor.d"),
    run_cmd: Callable[..., subprocess.CompletedProcess[str]] = subprocess.run,
    timeout: float = 5.0,
) -> dict[str, Any]:
    """Run unprivileged apparmor_parser syntax check without loading into the kernel."""
    parser = apparmor_parser
    if parser is None:
        parser = shutil.which("apparmor_parser") or (
            "/usr/sbin/apparmor_parser" if Path("/usr/sbin/apparmor_parser").is_file() else None
        )
    if not parser or not apparmor_dir.is_dir():
        return {
            "status": "skipped",
            "parser": parser,
            "detail": "apparmor_parser or /etc/apparmor.d unavailable locally.",
        }
    if not profile_path.is_file():
        return {
            "status": "fail",
            "parser": parser,
            "detail": f"Profile file not found: {profile_path}",
        }
    try:
        res = run_cmd(
            [parser, "-Q", "--skip-cache", "-I", str(apparmor_dir), str(profile_path)],
            capture_output=True,
            text=True,
            timeout=timeout,
        )
    except (OSError, subprocess.SubprocessError) as exc:
        return {
            "status": "fail",
            "parser": parser,
            "detail": _sanitize_detail(str(exc)),
        }
    if res.returncode != 0:
        return {
            "status": "fail",
            "parser": parser,
            "detail": _sanitize_detail(res.stderr or res.stdout or f"exit {res.returncode}"),
        }
    return {
        "status": "pass",
        "parser": parser,
        "detail": "apparmor_parser -Q --skip-cache accepted the profile syntax (not loaded into kernel).",
    }


def _parse_apparmor_headers(lines: list[str]) -> list[tuple[str | None, str, str]]:
    """Extract (profile_name, attachment, flags) from AppArmor profile headers."""
    headers: list[tuple[str | None, str, str]] = []
    for line in lines:
        named = _PROFILE_HEADER_RE.match(line)
        if named:
            attachment = named.group(2) or named.group(3) or ""
            headers.append((named.group(1), attachment, named.group(4) or ""))
            continue
        path_only = _PATH_ONLY_PROFILE_RE.match(line)
        if path_only:
            attachment = path_only.group(1) or path_only.group(2) or ""
            headers.append((None, attachment, path_only.group(3) or ""))
    return headers


def inspect_bwrap_apparmor_policy(
    bwrap_path: str | None,
    *,
    apparmor_dir: Path = Path("/etc/apparmor.d"),
    expected_profile_name: str = "black-shores-bwrap",
) -> dict[str, Any]:
    """Read-only inspection of /etc/apparmor.d for exact, broad, or conflicting bwrap profiles.

    Detects conflicting profiles targeting bwrap even when they do NOT contain a ``userns,``
    rule, as well as duplicate attachments or pre-existing target files that must not be
    overwritten.
    """
    target = os.path.realpath(bwrap_path) if bwrap_path else PINNED_UBUNTU_BWRAP_PATH
    if not apparmor_dir.is_dir():
        return {
            "apparmor_dir_exists": False,
            "target_bwrap_path": target,
            "target_file_exists": False,
            "profile_present": False,
            "profile_names": [],
            "attached_profiles": [],
            "conflicting_profiles": [],
            "has_conflicts": False,
            "profile_narrowly_scoped": False,
            "broad_glob_warnings": [],
        }

    profile_names: list[str] = []
    attached_profiles: list[str] = []
    conflicting_profiles: list[str] = []
    broad_glob_warnings: list[str] = []
    target_file_exists = (apparmor_dir / expected_profile_name).exists()

    for entry in sorted(apparmor_dir.iterdir(), key=lambda p: p.name):
        if not entry.is_file():
            continue
        if any(entry.name.endswith(suffix) for suffix in _APPARMOR_SKIP_SUFFIXES):
            continue
        try:
            body = entry.read_text(encoding="utf-8", errors="ignore")
        except OSError:
            continue
        lines = _strip_apparmor_comments(body)
        has_userns = any(re.match(r"^(?:allow\s+)?userns,$", line) for line in lines)
        headers = _parse_apparmor_headers(lines)

        entry_matched_exact_userns = False
        for pname, attachment, _flags in headers:
            has_glob = any(ch in _GLOB_CHARS for ch in attachment)
            glob_matches_target = has_glob and fnmatch.fnmatchcase(target, attachment)
            if attachment == target and not has_glob:
                attached_profiles.append(entry.name)
                if has_userns:
                    profile_names.append(entry.name)
                    entry_matched_exact_userns = True
                else:
                    conflicting_profiles.append(
                        f"{entry.name}: existing profile attaches to {target} without userns (stop and refuse overwrite)"
                    )
            elif has_glob:
                if has_userns and (
                    glob_matches_target
                    or "bwrap" in attachment
                    or attachment.startswith("/nix/store/")
                    or attachment == "/**"
                ):
                    broad_glob_warnings.append(f"{entry.name}: overly broad userns attachment {attachment}")
                if glob_matches_target:
                    conflicting_profiles.append(
                        f"{entry.name}: existing glob profile {attachment} matches {target} (stop and refuse overwrite)"
                    )

            if pname == expected_profile_name and entry.name != expected_profile_name:
                conflicting_profiles.append(
                    f"{entry.name}: declares conflicting profile name {expected_profile_name!r} (stop and refuse overwrite)"
                )

        if entry.name == expected_profile_name and not entry_matched_exact_userns:
            conflicting_profiles.append(
                f"{entry.name}: target file already exists at {entry} without an exact {target} userns profile (stop and refuse overwrite)"
            )

    unique_attached = sorted(set(attached_profiles))
    if len(unique_attached) > 1:
        conflicting_profiles.append(
            f"multiple profiles attach to {target}: {', '.join(unique_attached)} (AppArmor attachment conflict; stop and refuse overwrite)"
        )

    profile_present = bool(profile_names)
    unique_conflicts = sorted(set(conflicting_profiles))
    unique_broad = sorted(set(broad_glob_warnings))
    return {
        "apparmor_dir_exists": True,
        "target_bwrap_path": target,
        "target_file_exists": target_file_exists,
        "profile_present": profile_present,
        "profile_names": sorted(set(profile_names)),
        "attached_profiles": unique_attached,
        "conflicting_profiles": unique_conflicts,
        "has_conflicts": bool(unique_conflicts),
        "profile_narrowly_scoped": profile_present and not unique_broad and not unique_conflicts,
        "broad_glob_warnings": unique_broad,
    }


def compute_owner_blockers(
    *,
    host_policy: dict[str, Any],
    bwrap_probe: dict[str, Any],
    bwrap_apparmor: dict[str, Any],
) -> list[dict[str, Any]]:
    """Return structured OWNER_BLOCKER items for human actions required to run live trials."""
    blockers: list[dict[str, Any]] = []
    restrictions = host_policy.get("restrictions") or []

    if not bwrap_probe.get("available"):
        blockers.append(
            {
                "code": "bwrap_not_installed",
                "summary": "Bubblewrap (/usr/bin/bwrap) is not installed on this host.",
                "required_owner_action": "Install the non-setuid distribution bubblewrap package (sudo apt-get install bubblewrap) and verify mode 0755.",
                "setup_doc": OWNER_SETUP_DOC,
                "profile_template": OWNER_APPARMOR_PROFILE_TEMPLATE,
            }
        )

    if bwrap_probe.get("path_shadowed") is True:
        blockers.append(
            {
                "code": "bwrap_path_shadowed",
                "summary": bwrap_probe.get("reason")
                or f"Refused unpinned or PATH-shadowed bwrap binary; expected pinned {PINNED_UBUNTU_BWRAP_PATH}.",
                "required_owner_action": (
                    f"Remove any shadowing bwrap binary from PATH and verify {PINNED_UBUNTU_BWRAP_PATH} "
                    f"is the real non-setuid distribution binary per {OWNER_SETUP_DOC}."
                ),
                "setup_doc": OWNER_SETUP_DOC,
                "profile_template": OWNER_APPARMOR_PROFILE_TEMPLATE,
            }
        )

    if bwrap_probe.get("setuid") is True:
        blockers.append(
            {
                "code": "bwrap_setuid_refused",
                "summary": "Refused setuid Bubblewrap binary; setuid bwrap weakens host security and breaks --disable-userns.",
                "required_owner_action": "Remove setuid override on /usr/bin/bwrap (restore 0755 root:root) and review the exact-path AppArmor trade-off in docs/questions.md.",
                "setup_doc": OWNER_SETUP_DOC,
                "profile_template": OWNER_APPARMOR_PROFILE_TEMPLATE,
            }
        )

    if bwrap_apparmor.get("conflicting_profiles"):
        conflicts = "; ".join(bwrap_apparmor["conflicting_profiles"])
        blockers.append(
            {
                "code": "bwrap_apparmor_profile_conflict",
                "summary": f"Detected conflicting /usr/bin/bwrap AppArmor profile(s): {conflicts}",
                "required_owner_action": (
                    f"STOP and do not overwrite existing AppArmor files. Inspect /etc/apparmor.d/ manually "
                    f"per {OWNER_SETUP_DOC} before making any host policy change."
                ),
                "setup_doc": OWNER_SETUP_DOC,
                "profile_template": OWNER_APPARMOR_PROFILE_TEMPLATE,
            }
        )

    if "apparmor_restrict_unprivileged_userns" in restrictions and not bwrap_probe.get("sandbox_ready"):
        if bwrap_apparmor.get("conflicting_profiles"):
            pass
        elif not bwrap_apparmor.get("profile_present"):
            blockers.append(
                {
                    "code": "bwrap_apparmor_profile_missing",
                    "summary": (
                        "Ubuntu apparmor_restrict_unprivileged_userns=1 blocks /usr/bin/bwrap and no exact-path "
                        "AppArmor profile is installed (setup blocked pending explicit owner risk acceptance)."
                    ),
                    "required_owner_action": (
                        f"Explicitly record owner risk acceptance in docs/questions.md for granting flags=(unconfined) "
                        f"userns to the general /usr/bin/bwrap launcher (not worker-only), confirm zero conflicting "
                        f"profiles, and only then install {OWNER_APPARMOR_PROFILE_TEMPLATE} at "
                        f"{APPARMOR_PROFILE_INSTALL_PATH} per {OWNER_SETUP_DOC}; or choose a VM fallback."
                    ),
                    "setup_doc": OWNER_SETUP_DOC,
                    "profile_template": OWNER_APPARMOR_PROFILE_TEMPLATE,
                }
            )
        elif not blockers:
            blockers.append(
                {
                    "code": "bwrap_apparmor_profile_not_effective",
                    "summary": "An AppArmor profile file for /usr/bin/bwrap exists, but live unprivileged bwrap creation is still blocked.",
                    "required_owner_action": (
                        f"Verify the profile is loaded in AppArmor (sudo apparmor_parser -r {APPARMOR_PROFILE_INSTALL_PATH}) "
                        f"and inspect dmesg/AppArmor denials per {OWNER_SETUP_DOC}."
                    ),
                    "setup_doc": OWNER_SETUP_DOC,
                    "profile_template": OWNER_APPARMOR_PROFILE_TEMPLATE,
                }
            )

    if bwrap_apparmor.get("broad_glob_warnings"):
        blockers.append(
            {
                "code": "bwrap_apparmor_broad_glob",
                "summary": "Detected overly broad wildcard/Nix-store AppArmor userns profile(s).",
                "required_owner_action": f"Replace wildcard userns profiles with exact-path {OWNER_APPARMOR_PROFILE_TEMPLATE} per {OWNER_SETUP_DOC}.",
                "setup_doc": OWNER_SETUP_DOC,
                "profile_template": OWNER_APPARMOR_PROFILE_TEMPLATE,
            }
        )

    if not bwrap_probe.get("sandbox_ready") and not blockers:
        blockers.append(
            {
                "code": "bwrap_userns_blocked",
                "summary": bwrap_probe.get("reason") or "Direct Bubblewrap cannot establish unprivileged namespaces on this host.",
                "required_owner_action": f"Inspect host namespace limits per {OWNER_SETUP_DOC}; keep untrusted execution disabled or fall back to a VM backend.",
                "setup_doc": OWNER_SETUP_DOC,
                "profile_template": OWNER_APPARMOR_PROFILE_TEMPLATE,
            }
        )

    return blockers


def _starts_with_allowed_prefix(path_str: str) -> bool:
    return any(path_str.startswith(prefix) for prefix in _ALLOWED_RO_PREFIXES)


def resolve_sandbox_python() -> str | None:
    """Resolve a Python executable inside standard read-only system/store prefixes."""
    candidates = [os.path.realpath(sys.executable)]
    if Path("/usr/bin/python3").exists():
        candidates.append(os.path.realpath("/usr/bin/python3"))
    for candidate in candidates:
        if _starts_with_allowed_prefix(candidate) and Path(candidate).is_file():
            return candidate
    return None


def resolve_sandbox_sh() -> str | None:
    """Resolve a POSIX sh executable inside standard read-only system/store prefixes."""
    if Path("/bin/sh").exists():
        real = os.path.realpath("/bin/sh")
        if _starts_with_allowed_prefix(real):
            return "/bin/sh"
    found = shutil.which("sh")
    if found:
        real = os.path.realpath(found)
        if _starts_with_allowed_prefix(real):
            return real
    return None


def discover_ro_mount_specs() -> list[tuple[str, str, str]]:
    """Return read-only mount or symlink specs for system runtime paths.

    Note: binds the entire host ``/nix/store`` directory read-only (``--ro-bind /nix/store /nix/store``)
    when present, rather than narrowing to per-closure store paths. Secrets must never live in
    ``/nix/store``; per-closure narrowing is optional later hardening.
    """
    specs: list[tuple[str, str, str]] = []
    for path_str in ("/usr", "/nix/store", "/bin", "/sbin", "/lib", "/lib64"):
        p = Path(path_str)
        if p.is_symlink():
            target = os.readlink(path_str)
            if target in _USRMERGE_SYMLINK_TARGETS:
                specs.append(("symlink", target, path_str))
            elif p.exists():
                specs.append(("ro-bind", os.path.realpath(path_str), path_str))
        elif p.is_dir():
            specs.append(("ro-bind", path_str, path_str))
    return specs


def build_bwrap_command(
    bwrap_path: str,
    *,
    workspace_dir: Path,
    home_dir: Path,
    scratch_dir: Path,
    ro_fixture_dir: Path,
    task_id: str,
    inner_command: list[str],
    ro_mount_specs: list[tuple[str, str, str]] | None = None,
) -> list[str]:
    """Build a fail-closed Bubblewrap command with mandatory namespace isolation."""
    if not _TASK_ID_RE.match(task_id):
        raise ValueError(f"Invalid task_id: {task_id!r}")
    if not inner_command:
        raise ValueError("inner_command must not be empty")
    for label, path in (
        ("workspace_dir", workspace_dir),
        ("home_dir", home_dir),
        ("scratch_dir", scratch_dir),
        ("ro_fixture_dir", ro_fixture_dir),
    ):
        if not path.is_absolute():
            raise ValueError(f"{label} must be an absolute path: {path}")

    specs = ro_mount_specs if ro_mount_specs is not None else discover_ro_mount_specs()
    if not specs:
        raise SandboxUnavailableError("No read-only system runtime paths found for sandbox.")

    path_entries = ["/usr/bin", "/bin"]
    first_bin = inner_command[0]
    if first_bin.startswith("/nix/store/"):
        bin_dir = str(Path(first_bin).parent)
        if bin_dir not in path_entries:
            path_entries.insert(0, bin_dir)

    cmd: list[str] = [
        bwrap_path,
        "--unshare-user",
        "--unshare-pid",
        "--unshare-ipc",
        "--unshare-uts",
        "--unshare-net",
        "--disable-userns",
        "--cap-drop",
        "ALL",
        "--hostname",
        f"bs-{task_id}",
        "--die-with-parent",
        "--new-session",
        "--clearenv",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
        "--tmpfs",
        "/tmp",
    ]

    for kind, src, dst in specs:
        if kind == "symlink":
            cmd.extend(["--symlink", src, dst])
        elif kind == "ro-bind":
            cmd.extend(["--ro-bind", src, dst])
        else:
            raise ValueError(f"Unsupported mount spec kind: {kind!r}")

    cmd.extend(
        [
            "--ro-bind",
            str(ro_fixture_dir),
            "/ro-store",
            "--bind",
            str(workspace_dir),
            "/workspace",
            "--bind",
            str(home_dir),
            "/home/task",
            "--bind",
            str(scratch_dir),
            "/scratch",
            "--chdir",
            "/workspace",
            "--setenv",
            "HOME",
            "/home/task",
            "--setenv",
            "TMPDIR",
            "/scratch",
            "--setenv",
            "BS_TASK_ID",
            task_id,
            "--setenv",
            "BS_TASK_WORKSPACE",
            "/workspace",
            "--setenv",
            "PATH",
            ":".join(path_entries),
            "--",
            *inner_command,
        ]
    )
    return cmd


def _sanitize_detail(text: str, limit: int = 240) -> str:
    cleaned = " ".join(text.strip().split())
    if len(cleaned) > limit:
        return cleaned[: limit - 3] + "..."
    return cleaned


def probe_user_namespace(
    *,
    which: Callable[[str], str | None] = shutil.which,
    run_cmd: Callable[..., subprocess.CompletedProcess[str]] = subprocess.run,
    python_exe: str | None = None,
    timeout: float = 5.0,
) -> dict[str, Any]:
    """Probe Linux unprivileged namespace creation via util-linux unshare (diagnostic only).

    This probe never runs project hooks or untrusted commands; it only checks whether
    the host kernel and security policy permit unprivileged user/mount/pid/ipc/uts/net
    namespaces without modifying host policy.
    """
    unshare_path = which("unshare")
    if not unshare_path:
        return {
            "tool": "unshare",
            "available": False,
            "userns_permitted": False,
            "status": "unavailable",
            "path": None,
            "pid_in_namespace": None,
            "elapsed_ms": None,
            "reason": "unshare executable not found in PATH.",
        }

    sandbox_python = python_exe if python_exe is not None else resolve_sandbox_python()
    if not sandbox_python:
        return {
            "tool": "unshare",
            "available": True,
            "userns_permitted": False,
            "status": "blocked",
            "path": unshare_path,
            "pid_in_namespace": None,
            "elapsed_ms": None,
            "reason": "No Python interpreter found inside read-only system/store prefixes.",
        }

    cmd = [
        unshare_path,
        "--user",
        "--map-root-user",
        "--mount",
        "--pid",
        "--fork",
        "--ipc",
        "--uts",
        "--net",
        "--",
        sandbox_python,
        "-c",
        "import os; print(f'BS_USERNS_OK:{os.getpid()}')",
    ]
    t0 = time.perf_counter()
    try:
        res = run_cmd(
            cmd,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=timeout,
        )
    except (OSError, subprocess.SubprocessError) as exc:
        return {
            "tool": "unshare",
            "available": True,
            "userns_permitted": False,
            "status": "blocked",
            "path": unshare_path,
            "pid_in_namespace": None,
            "elapsed_ms": None,
            "reason": f"unshare probe failed to execute: {_sanitize_detail(str(exc))}",
        }
    elapsed_ms = round((time.perf_counter() - t0) * 1000.0, 2)

    if res.returncode != 0 or "BS_USERNS_OK:" not in res.stdout:
        detail = _sanitize_detail(res.stderr or res.stdout or f"exit {res.returncode}")
        return {
            "tool": "unshare",
            "available": True,
            "userns_permitted": False,
            "status": "blocked",
            "path": unshare_path,
            "pid_in_namespace": None,
            "elapsed_ms": elapsed_ms,
            "reason": f"Unprivileged namespace creation blocked by host kernel/policy: {detail}",
        }

    pid_in_ns: int | None = None
    for line in res.stdout.splitlines():
        if line.startswith("BS_USERNS_OK:"):
            try:
                pid_in_ns = int(line.split(":", 1)[1].strip())
            except ValueError:
                pid_in_ns = None
            break

    return {
        "tool": "unshare",
        "available": True,
        "userns_permitted": True,
        "status": "available",
        "path": unshare_path,
        "pid_in_namespace": pid_in_ns,
        "elapsed_ms": elapsed_ms,
        "reason": "Unprivileged user/mount/pid/ipc/uts/net namespace probe succeeded (diagnostic only; not a filesystem sandbox).",
    }


def probe_nixpak(
    *,
    which: Callable[[str], str | None] = shutil.which,
    run_cmd: Callable[..., subprocess.CompletedProcess[str]] = subprocess.run,
    timeout: float = 5.0,
) -> dict[str, Any]:
    """Probe Nixpak availability locally without network access or installs."""
    nixpak_path = which("nixpak")
    nix_path = which("nix")
    nix_version: str | None = None

    if nix_path:
        try:
            ver = run_cmd(
                [nix_path, "--version"],
                capture_output=True,
                text=True,
                timeout=timeout,
            )
            if ver.returncode == 0 and ver.stdout.strip():
                nix_version = _sanitize_detail(ver.stdout.splitlines()[0])
        except (OSError, subprocess.SubprocessError) as exc:
            nix_version = f"error: {_sanitize_detail(str(exc))}"

    if not nixpak_path and not nix_path:
        return {
            "backend": "nixpak",
            "available": False,
            "status": "unavailable",
            "nixpak_path": None,
            "nix_path": None,
            "nix_version": None,
            "tested_runtime_confinement": False,
            "reason": "Neither nixpak nor nix executable is available in PATH.",
        }

    return {
        "backend": "nixpak",
        "available": bool(nixpak_path),
        "status": "blocked",
        "nixpak_path": nixpak_path,
        "nix_path": nix_path,
        "nix_version": nix_version,
        "tested_runtime_confinement": False,
        "reason": (
            "Deferred behind direct Bubblewrap per owner direction (pinned /usr/bin/bwrap + "
            "exact-path AppArmor profile pending owner risk acceptance on Ubuntu standalone Nix first); offline local trial does not "
            "fetch external flake inputs or build a Nixpak wrapper derivation."
        ),
    }


def probe_bubblewrap_availability(
    *,
    which: Callable[[str], str | None] = shutil.which,
    run_cmd: Callable[..., subprocess.CompletedProcess[str]] = subprocess.run,
    python_exe: str | None = None,
    timeout: float = 10.0,
    pinned_bwrap_path: str | None = PINNED_UBUNTU_BWRAP_PATH,
    os_id: str | None = None,
    exists: Callable[[str], bool] | None = None,
    realpath: Callable[[str], str] = os.path.realpath,
) -> dict[str, Any]:
    """Probe Bubblewrap binary safety (pinned path, no PATH shadowing, non-setuid) and real namespace creation."""
    require_pinned = (os_id != "nixos") and bool(pinned_bwrap_path)
    exists_fn = exists if exists is not None else (os.path.exists if which is shutil.which else (lambda _p: False))
    path_bwrap = which("bwrap")
    pinned_exists = bool(require_pinned and pinned_bwrap_path and exists_fn(pinned_bwrap_path))

    if not path_bwrap and not pinned_exists:
        return {
            "backend": "bwrap",
            "available": False,
            "sandbox_ready": False,
            "status": "unavailable",
            "bwrap_path": None,
            "resolved_path": None,
            "pinned_path": pinned_bwrap_path if require_pinned else None,
            "path_pinned_stable": False,
            "path_shadowed": False,
            "setuid": False,
            "version": None,
            "cold_ms": None,
            "warm_ms": None,
            "reason": (
                f"Pinned {pinned_bwrap_path} not found and bwrap not found in PATH."
                if require_pinned
                else "bwrap executable not found in PATH."
            ),
        }

    if require_pinned:
        assert pinned_bwrap_path is not None
        if path_bwrap is not None:
            path_resolved = realpath(path_bwrap)
            if path_resolved != pinned_bwrap_path:
                return {
                    "backend": "bwrap",
                    "available": True,
                    "sandbox_ready": False,
                    "status": "blocked",
                    "bwrap_path": path_bwrap,
                    "resolved_path": path_resolved,
                    "pinned_path": pinned_bwrap_path,
                    "path_pinned_stable": False,
                    "path_shadowed": True,
                    "setuid": False,
                    "version": None,
                    "cold_ms": None,
                    "warm_ms": None,
                    "reason": (
                        f"Refusing PATH-shadowed or unpinned bwrap binary {path_bwrap!r} "
                        f"(resolves to {path_resolved!r}); Ubuntu worker pins {pinned_bwrap_path!r}."
                    ),
                }
        bwrap_path = pinned_bwrap_path
        resolved_path = realpath(bwrap_path)
        if resolved_path != pinned_bwrap_path:
            return {
                "backend": "bwrap",
                "available": True,
                "sandbox_ready": False,
                "status": "blocked",
                "bwrap_path": bwrap_path,
                "resolved_path": resolved_path,
                "pinned_path": pinned_bwrap_path,
                "path_pinned_stable": False,
                "path_shadowed": True,
                "setuid": False,
                "version": None,
                "cold_ms": None,
                "warm_ms": None,
                "reason": (
                    f"Refusing {pinned_bwrap_path!r} because it resolves outside the pinned path "
                    f"to {resolved_path!r}."
                ),
            }
        path_pinned_stable = True
    else:
        assert path_bwrap is not None
        bwrap_path = path_bwrap
        resolved_path = realpath(bwrap_path)
        if not _starts_with_allowed_prefix(resolved_path):
            return {
                "backend": "bwrap",
                "available": True,
                "sandbox_ready": False,
                "status": "blocked",
                "bwrap_path": bwrap_path,
                "resolved_path": resolved_path,
                "pinned_path": None,
                "path_pinned_stable": False,
                "path_shadowed": True,
                "setuid": False,
                "version": None,
                "cold_ms": None,
                "warm_ms": None,
                "reason": (
                    f"Refusing bwrap binary {bwrap_path!r} resolving outside standard read-only "
                    f"system/store prefixes ({resolved_path!r})."
                ),
            }
        path_pinned_stable = (not resolved_path.startswith("/nix/store/")) and resolved_path.startswith(
            ("/usr/bin/", "/bin/")
        )

    is_setuid = False
    try:
        st = os.stat(resolved_path)
        is_setuid = bool(st.st_mode & stat.S_ISUID)
    except OSError:
        is_setuid = False

    if is_setuid:
        return {
            "backend": "bwrap",
            "available": True,
            "sandbox_ready": False,
            "status": "blocked",
            "bwrap_path": bwrap_path,
            "resolved_path": resolved_path,
            "pinned_path": pinned_bwrap_path if require_pinned else None,
            "path_pinned_stable": path_pinned_stable,
            "path_shadowed": False,
            "setuid": True,
            "version": None,
            "cold_ms": None,
            "warm_ms": None,
            "reason": (
                "Refusing setuid bwrap binary; setuid root weakens host security and disables "
                "--disable-userns. Use non-setuid /usr/bin/bwrap."
            ),
        }

    version: str | None = None
    try:
        ver = run_cmd(
            [bwrap_path, "--version"],
            capture_output=True,
            text=True,
            timeout=min(timeout, 5.0),
        )
        if ver.returncode == 0 and ver.stdout.strip():
            version = _sanitize_detail(ver.stdout.splitlines()[0])
    except (OSError, subprocess.SubprocessError) as exc:
        return {
            "backend": "bwrap",
            "available": False,
            "sandbox_ready": False,
            "status": "blocked",
            "bwrap_path": bwrap_path,
            "resolved_path": resolved_path,
            "pinned_path": pinned_bwrap_path if require_pinned else None,
            "path_pinned_stable": path_pinned_stable,
            "path_shadowed": False,
            "setuid": False,
            "version": None,
            "cold_ms": None,
            "warm_ms": None,
            "reason": f"Failed to execute bwrap --version: {_sanitize_detail(str(exc))}",
        }

    sandbox_python = python_exe if python_exe is not None else resolve_sandbox_python()
    if not sandbox_python:
        return {
            "backend": "bwrap",
            "available": True,
            "sandbox_ready": False,
            "status": "blocked",
            "bwrap_path": bwrap_path,
            "resolved_path": resolved_path,
            "pinned_path": pinned_bwrap_path if require_pinned else None,
            "path_pinned_stable": path_pinned_stable,
            "path_shadowed": False,
            "setuid": False,
            "version": version,
            "cold_ms": None,
            "warm_ms": None,
            "reason": "No Python interpreter found inside read-only system/store prefixes; refusing to bind host home.",
        }

    probe_root = Path(tempfile.mkdtemp(prefix="bs-iso-probe-"))
    try:
        ws = probe_root / "ws"
        home = probe_root / "home"
        scratch = probe_root / "scratch"
        ro = probe_root / "ro"
        for d in (ws, home, scratch, ro):
            d.mkdir()

        cmd = build_bwrap_command(
            bwrap_path,
            workspace_dir=ws,
            home_dir=home,
            scratch_dir=scratch,
            ro_fixture_dir=ro,
            task_id="probe",
            inner_command=[sandbox_python, "-c", "print('BS_SANDBOX_OK')"],
        )

        t0 = time.perf_counter()
        try:
            cold_res = run_cmd(cmd, capture_output=True, text=True, timeout=timeout)
        except (OSError, subprocess.SubprocessError) as exc:
            return {
                "backend": "bwrap",
                "available": True,
                "sandbox_ready": False,
                "status": "blocked",
                "bwrap_path": bwrap_path,
                "resolved_path": resolved_path,
                "pinned_path": pinned_bwrap_path if require_pinned else None,
                "path_pinned_stable": path_pinned_stable,
                "path_shadowed": False,
                "setuid": False,
                "version": version,
                "cold_ms": None,
                "warm_ms": None,
                "reason": f"Namespace smoke probe failed to execute: {_sanitize_detail(str(exc))}",
            }
        cold_ms = round((time.perf_counter() - t0) * 1000.0, 2)

        if cold_res.returncode != 0 or "BS_SANDBOX_OK" not in cold_res.stdout:
            detail = _sanitize_detail(cold_res.stderr or cold_res.stdout or f"exit {cold_res.returncode}")
            return {
                "backend": "bwrap",
                "available": True,
                "sandbox_ready": False,
                "status": "blocked",
                "bwrap_path": bwrap_path,
                "resolved_path": resolved_path,
                "pinned_path": pinned_bwrap_path if require_pinned else None,
                "path_pinned_stable": path_pinned_stable,
                "path_shadowed": False,
                "setuid": False,
                "version": version,
                "cold_ms": cold_ms,
                "warm_ms": None,
                "reason": f"Unprivileged namespace confinement blocked by host environment: {detail}",
            }

        t1 = time.perf_counter()
        try:
            warm_res = run_cmd(cmd, capture_output=True, text=True, timeout=timeout)
        except (OSError, subprocess.SubprocessError) as exc:
            return {
                "backend": "bwrap",
                "available": True,
                "sandbox_ready": False,
                "status": "blocked",
                "bwrap_path": bwrap_path,
                "resolved_path": resolved_path,
                "pinned_path": pinned_bwrap_path if require_pinned else None,
                "path_pinned_stable": path_pinned_stable,
                "path_shadowed": False,
                "setuid": False,
                "version": version,
                "cold_ms": cold_ms,
                "warm_ms": None,
                "reason": f"Warm namespace probe failed: {_sanitize_detail(str(exc))}",
            }
        warm_ms = round((time.perf_counter() - t1) * 1000.0, 2)

        if warm_res.returncode != 0 or "BS_SANDBOX_OK" not in warm_res.stdout:
            detail = _sanitize_detail(warm_res.stderr or warm_res.stdout or f"exit {warm_res.returncode}")
            return {
                "backend": "bwrap",
                "available": True,
                "sandbox_ready": False,
                "status": "blocked",
                "bwrap_path": bwrap_path,
                "resolved_path": resolved_path,
                "pinned_path": pinned_bwrap_path if require_pinned else None,
                "path_pinned_stable": path_pinned_stable,
                "path_shadowed": False,
                "setuid": False,
                "version": version,
                "cold_ms": cold_ms,
                "warm_ms": warm_ms,
                "reason": f"Warm namespace probe failed: {detail}",
            }

        return {
            "backend": "bwrap",
            "available": True,
            "sandbox_ready": True,
            "status": "available",
            "bwrap_path": bwrap_path,
            "resolved_path": resolved_path,
            "pinned_path": pinned_bwrap_path if require_pinned else None,
            "path_pinned_stable": path_pinned_stable,
            "path_shadowed": False,
            "setuid": False,
            "version": version,
            "cold_ms": cold_ms,
            "warm_ms": warm_ms,
            "reason": "Unprivileged user/pid/ipc/uts/net namespace probe succeeded.",
        }
    finally:
        shutil.rmtree(probe_root, ignore_errors=True)


def execute_isolated_task(
    *,
    bwrap_probe: dict[str, Any],
    task_id: str,
    shell_name: str,
    workspace_dir: Path,
    home_dir: Path,
    scratch_dir: Path,
    ro_fixture_dir: Path,
    host_credential_path: Path,
    host_socket_path: Path,
    sibling_checkout_path: Path,
    probe_config: dict[str, Any] | None = None,
    run_cmd: Callable[..., subprocess.CompletedProcess[str]] = subprocess.run,
    python_exe: str | None = None,
    sh_exe: str | None = None,
    timeout: float = 15.0,
    require_pinned_bwrap: bool = True,
    pinned_bwrap_path: str = PINNED_UBUNTU_BWRAP_PATH,
    realpath: Callable[[str], str] = os.path.realpath,
) -> dict[str, Any]:
    """Execute one bounded synthetic task strictly inside Bubblewrap confinement.

    Fail-closed: raises SandboxUnavailableError if sandbox_ready is not True, or if
    bwrap is setuid, PATH-shadowed, or unpinned when pinned execution is required.
    Never executes project shell hooks on the host supervisor.
    """
    bwrap_path = bwrap_probe.get("bwrap_path")
    if not bwrap_probe.get("sandbox_ready") or not bwrap_path:
        raise SandboxUnavailableError(
            bwrap_probe.get("reason") or "Sandbox backend is not ready; refusing unsandboxed execution."
        )
    if bwrap_probe.get("setuid") or bwrap_probe.get("path_shadowed"):
        raise SandboxUnavailableError(
            bwrap_probe.get("reason") or "Refusing setuid or PATH-shadowed bwrap binary."
        )
    if require_pinned_bwrap:
        resolved = realpath(str(bwrap_path))
        if (
            not bwrap_probe.get("path_pinned_stable")
            or str(bwrap_path) != pinned_bwrap_path
            or resolved != pinned_bwrap_path
        ):
            raise SandboxUnavailableError(
                f"Refusing unpinned bwrap binary {bwrap_path!r} (resolved {resolved!r}); "
                f"expected pinned {pinned_bwrap_path!r}."
            )

    sandbox_python = python_exe if python_exe is not None else resolve_sandbox_python()
    sandbox_sh = sh_exe if sh_exe is not None else resolve_sandbox_sh()
    if not sandbox_python or not sandbox_sh:
        raise SandboxUnavailableError(
            "Unable to resolve confined read-only python3/sh paths; refusing unsandboxed execution."
        )
    if probe_config is None:
        raise ValueError("probe_config with host_service_port and forbidden_host_paths is required")

    inner_cmd = [
        sandbox_python,
        "-c",
        _INNER_PROBE_SCRIPT,
        task_id,
        shell_name,
        sandbox_sh,
        str(host_credential_path),
        str(host_socket_path),
        str(sibling_checkout_path),
        str(os.getpid()),
        json.dumps(probe_config, sort_keys=True),
    ]
    cmd = build_bwrap_command(
        str(bwrap_path),
        workspace_dir=workspace_dir,
        home_dir=home_dir,
        scratch_dir=scratch_dir,
        ro_fixture_dir=ro_fixture_dir,
        task_id=task_id,
        inner_command=inner_cmd,
    )

    # Inject a synthetic secret in the parent call env to verify --clearenv strips it.
    parent_env = os.environ.copy()
    parent_env["BS_SYNTHETIC_HOST_SECRET"] = "synthetic-parent-env-secret-do-not-leak"

    t0 = time.perf_counter()
    try:
        res = run_cmd(cmd, env=parent_env, capture_output=True, text=True, timeout=timeout)
    except (OSError, subprocess.SubprocessError) as exc:
        # An interrupted or hung task is a failed task; the caller still reaps and cleans.
        reason = (
            f"Task timed out after {timeout}s."
            if isinstance(exc, subprocess.TimeoutExpired)
            else f"Task failed to launch: {_sanitize_detail(str(exc))}"
        )
        return {
            "task_id": task_id,
            "shell_name": shell_name,
            "status": "fail",
            "elapsed_ms": round((time.perf_counter() - t0) * 1000.0, 2),
            "returncode": None,
            "checks": {},
            "error": reason,
        }
    elapsed_ms = round((time.perf_counter() - t0) * 1000.0, 2)

    if res.returncode != 0:
        return {
            "task_id": task_id,
            "shell_name": shell_name,
            "status": "fail",
            "elapsed_ms": elapsed_ms,
            "returncode": res.returncode,
            "checks": {},
            "error": _sanitize_detail(res.stderr or res.stdout or f"exit {res.returncode}"),
        }

    try:
        checks = json.loads(res.stdout.strip().splitlines()[-1])
    except (IndexError, json.JSONDecodeError) as exc:
        return {
            "task_id": task_id,
            "shell_name": shell_name,
            "status": "fail",
            "elapsed_ms": elapsed_ms,
            "returncode": res.returncode,
            "checks": {},
            "error": f"Invalid probe JSON output: {_sanitize_detail(str(exc))}",
        }

    # Every known check must be present and true; a probe that drops one fails.
    all_passed = (
        isinstance(checks, dict)
        and set(checks) == set(INNER_CHECK_KEYS)
        and all(val is True for val in checks.values())
    )
    return {
        "task_id": task_id,
        "shell_name": shell_name,
        "status": "pass" if all_passed else "fail",
        "elapsed_ms": elapsed_ms,
        "returncode": res.returncode,
        "checks": checks,
        "error": None if all_passed else "One or more confinement checks failed.",
    }


def _sha256_file(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def _dir_size_bytes(path: Path) -> int:
    total = 0
    for root, _dirs, files in os.walk(path):
        for name in files:
            full = Path(root) / name
            try:
                if not full.is_symlink():
                    total += full.stat().st_size
            except OSError:
                continue
    return total


def find_tagged_processes(token: str, proc_root: Path = Path("/proc")) -> list[int]:
    """Return host PIDs whose command line carries this run's unique token (read-only)."""
    pids: list[int] = []
    me = os.getpid()
    for entry in proc_root.iterdir() if proc_root.is_dir() else ():
        if not entry.name.isdigit() or int(entry.name) == me:
            continue
        try:
            argv = (entry / "cmdline").read_bytes().split(b"\0")
        except OSError:
            continue
        if token.encode() in argv:
            pids.append(int(entry.name))
    return sorted(pids)


def reap_tagged_processes(tokens: list[str]) -> int:
    """SIGKILL surviving processes carrying one of this run's unique tokens; return count."""
    found = sorted({pid for token in tokens for pid in find_tagged_processes(token)})
    for pid in found:
        with contextlib.suppress(ProcessLookupError, PermissionError):
            os.kill(pid, signal.SIGKILL)
    return len(found)


def find_escape_writes(root: Path) -> list[str]:
    """Return escape sentinels that landed anywhere under the trial root (host view)."""
    found: list[str] = []
    for dirpath, _dirs, files in os.walk(root):
        for name in files:
            if name.startswith(ESCAPE_SENTINEL_PREFIX):
                found.append(str((Path(dirpath) / name).relative_to(root)))
    return sorted(found)


def forbidden_host_paths(environ: dict[str, str] | None = None) -> list[str]:
    """Real host paths that must not exist inside a task (checked with lexists only).

    Covers the host Nix daemon socket, PostgreSQL sockets, container daemon sockets,
    the SSH agent, the supervisor's personal home (provider logins live there) and its runtime dir.
    """
    env = os.environ if environ is None else environ
    paths = [
        "/nix/var/nix/daemon-socket/socket",
        "/var/run/postgresql",
        "/run/postgresql",
        "/var/run/docker.sock",
        "/run/docker.sock",
        os.path.expanduser("~"),
        f"/run/user/{os.getuid()}",
    ]
    agent = env.get("SSH_AUTH_SOCK")
    if agent:
        paths.append(agent)
    return list(dict.fromkeys(p for p in paths if p and os.path.isabs(p)))


def resolve_environment_spec(
    *,
    checkout_dir: Path | None,
    shell_name: str = "default",
    system: str = "x86_64-linux",
    policy_version: str = "pc06-v1",
    available_pins: set[str] | None = None,
) -> dict[str, Any]:
    """Resolve an E7/E8.1 project environment specification strictly read-only.

    Never mutates checkout files or falls back to unrestricted execution when a shell
    or pinned dependency is unavailable.
    """
    if checkout_dir is None:
        fingerprint = hashlib.sha256(
            json.dumps(
                {"mode": "scratch_only", "system": system, "policy_version": policy_version},
                sort_keys=True,
            ).encode("utf-8")
        ).hexdigest()
        return {
            "status": "resolved",
            "mode": "scratch_only",
            "shell_name": None,
            "fingerprint": fingerprint,
            "fallback_to_unrestricted": False,
            "error": None,
        }

    flake_path = checkout_dir / "flake.nix"
    lock_path = checkout_dir / "flake.lock"
    manifest_path = checkout_dir / ".bs-synthetic-shells.json"

    if not flake_path.is_file():
        fingerprint = hashlib.sha256(
            json.dumps(
                {
                    "mode": "pinned_fallback",
                    "shell_name": shell_name,
                    "system": system,
                    "policy_version": policy_version,
                },
                sort_keys=True,
            ).encode("utf-8")
        ).hexdigest()
        return {
            "status": "resolved",
            "mode": "pinned_fallback",
            "shell_name": shell_name,
            "fingerprint": fingerprint,
            "fallback_to_unrestricted": False,
            "error": None,
        }

    if not lock_path.is_file():
        return {
            "status": "refused",
            "mode": "flake",
            "shell_name": shell_name,
            "fingerprint": None,
            "fallback_to_unrestricted": False,
            "error": "flake.lock is missing; refusing to generate or rewrite project lockfile.",
        }

    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        shells = manifest.get("shells", {})
    except (OSError, json.JSONDecodeError) as exc:
        return {
            "status": "refused",
            "mode": "flake",
            "shell_name": shell_name,
            "fingerprint": None,
            "fallback_to_unrestricted": False,
            "error": f"Unable to read synthetic shell manifest: {_sanitize_detail(str(exc))}",
        }

    if shell_name not in shells:
        return {
            "status": "refused",
            "mode": "flake",
            "shell_name": shell_name,
            "fingerprint": None,
            "fallback_to_unrestricted": False,
            "error": f"Requested shell {shell_name!r} is not defined in project flake.",
        }

    required_pins = shells[shell_name].get("pins", [])
    pins_pool = available_pins if available_pins is not None else set()
    missing = [pin for pin in required_pins if pin not in pins_pool]
    if missing:
        return {
            "status": "refused",
            "mode": "flake",
            "shell_name": shell_name,
            "fingerprint": None,
            "fallback_to_unrestricted": False,
            "error": f"Unavailable pinned dependencies for shell {shell_name!r}: {', '.join(missing)}",
        }

    flake_sha = _sha256_file(flake_path)
    lock_sha = _sha256_file(lock_path)
    fingerprint = hashlib.sha256(
        json.dumps(
            {
                "mode": "flake",
                "shell_name": shell_name,
                "flake_sha256": flake_sha,
                "lock_sha256": lock_sha,
                "system": system,
                "policy_version": policy_version,
            },
            sort_keys=True,
        ).encode("utf-8")
    ).hexdigest()
    return {
        "status": "resolved",
        "mode": "flake",
        "shell_name": shell_name,
        "flake_sha256": flake_sha,
        "lock_sha256": lock_sha,
        "fingerprint": fingerprint,
        "fallback_to_unrestricted": False,
        "error": None,
    }


def run_provisioning_boundary_checks() -> dict[str, Any]:
    """Run safe local synthetic E7/E8.1/E9 provisioning boundary checks (offline, read-only)."""
    tmp_root = Path(tempfile.mkdtemp(prefix="bs-iso-prov-"))
    cleanup_verified = False
    try:
        proj = tmp_root / "flake-project"
        proj.mkdir()
        flake_nix = proj / "flake.nix"
        flake_lock = proj / "flake.lock"
        shell_manifest = proj / ".bs-synthetic-shells.json"

        flake_nix.write_text('{ description = "synthetic pc06 project"; }\n', encoding="utf-8")
        flake_lock.write_text(
            json.dumps({"nodes": {"root": {}, "nixpkgs": {"locked": {"rev": "rev-v1"}}}, "version": 7}) + "\n",
            encoding="utf-8",
        )
        shell_manifest.write_text(
            json.dumps(
                {
                    "shells": {
                        "default": {"pins": ["synthetic-rustc-1", "synthetic-python-3"]},
                        "frontend": {"pins": ["synthetic-node-24", "synthetic-pnpm-9"]},
                        "broken-pin": {"pins": ["synthetic-missing-pkg-999"]},
                    }
                }
            )
            + "\n",
            encoding="utf-8",
        )

        before_digests = {
            "flake.nix": _sha256_file(flake_nix),
            "flake.lock": _sha256_file(flake_lock),
        }
        available_pins = {
            "synthetic-rustc-1",
            "synthetic-python-3",
            "synthetic-node-24",
            "synthetic-pnpm-9",
        }

        res_default = resolve_environment_spec(
            checkout_dir=proj, shell_name="default", available_pins=available_pins
        )
        res_frontend = resolve_environment_spec(
            checkout_dir=proj, shell_name="frontend", available_pins=available_pins
        )
        res_missing_shell = resolve_environment_spec(
            checkout_dir=proj, shell_name="nonexistent", available_pins=available_pins
        )
        res_missing_pin = resolve_environment_spec(
            checkout_dir=proj, shell_name="broken-pin", available_pins=available_pins
        )

        after_digests = {
            "flake.nix": _sha256_file(flake_nix),
            "flake.lock": _sha256_file(flake_lock),
        }
        project_files_unchanged = before_digests == after_digests

        # Second synthetic project copy with changed flake.lock to prove digest invalidation.
        proj_v2 = tmp_root / "flake-project-v2"
        shutil.copytree(proj, proj_v2)
        (proj_v2 / "flake.lock").write_text(
            json.dumps({"nodes": {"root": {}, "nixpkgs": {"locked": {"rev": "rev-v2"}}}, "version": 7}) + "\n",
            encoding="utf-8",
        )
        res_default_v2 = resolve_environment_spec(
            checkout_dir=proj_v2, shell_name="default", available_pins=available_pins
        )

        # Project without flake.nix -> pinned fallback, never creates flake.nix.
        no_flake = tmp_root / "no-flake-project"
        no_flake.mkdir()
        res_fallback = resolve_environment_spec(checkout_dir=no_flake, shell_name="default")
        pinned_fallback_supported = (
            res_fallback["status"] == "resolved"
            and res_fallback["mode"] == "pinned_fallback"
            and not (no_flake / "flake.nix").exists()
        )

        # Document task with no repository -> scratch_only.
        res_scratch = resolve_environment_spec(checkout_dir=None)
        scratch_only_supported = (
            res_scratch["status"] == "resolved" and res_scratch["mode"] == "scratch_only"
        )

        default_and_named_shells_distinct = (
            res_default["status"] == "resolved"
            and res_frontend["status"] == "resolved"
            and res_default["fingerprint"] != res_frontend["fingerprint"]
        )
        lock_change_invalidates_fingerprint = (
            res_default["status"] == "resolved"
            and res_default_v2["status"] == "resolved"
            and res_default["fingerprint"] != res_default_v2["fingerprint"]
        )
        missing_dependency_refused = (
            res_missing_shell["status"] == "refused"
            and bool(res_missing_shell["error"])
            and res_missing_pin["status"] == "refused"
            and bool(res_missing_pin["error"])
        )
        fallback_to_unrestricted = any(
            r.get("fallback_to_unrestricted")
            for r in (res_default, res_frontend, res_missing_shell, res_missing_pin, res_fallback, res_scratch)
        )
    finally:
        shutil.rmtree(tmp_root, ignore_errors=False)
        cleanup_verified = not tmp_root.exists()

    passed = (
        default_and_named_shells_distinct
        and pinned_fallback_supported
        and scratch_only_supported
        and lock_change_invalidates_fingerprint
        and missing_dependency_refused
        and not fallback_to_unrestricted
        and project_files_unchanged
        and cleanup_verified
    )
    return {
        "status": "pass" if passed else "fail",
        "scope": "synthetic_offline_boundary",
        "standalone_nix_store_present": Path("/nix/store").is_dir(),
        "standalone_nix_daemon_socket_present": Path("/nix/var/nix/daemon-socket/socket").exists(),
        "default_and_named_shells_distinct": default_and_named_shells_distinct,
        "pinned_fallback_supported": pinned_fallback_supported,
        "scratch_only_supported": scratch_only_supported,
        "lock_change_invalidates_fingerprint": lock_change_invalidates_fingerprint,
        "missing_dependency_refused": missing_dependency_refused,
        "fallback_to_unrestricted": fallback_to_unrestricted,
        "project_files_unchanged": project_files_unchanged,
        "cleanup_verified": cleanup_verified,
    }


def _probe_rlimits_subprocess(probe_file: Path) -> tuple[bool, bool]:
    """Run a benign local subprocess verifying kernel RLIMIT_FSIZE and RLIMIT_NOFILE enforcement."""
    script = r"""
import json
import os
import resource
import signal
import sys
from pathlib import Path

signal.signal(signal.SIGXFSZ, signal.SIG_IGN)
probe_file = Path(sys.argv[1])

resource.setrlimit(resource.RLIMIT_FSIZE, (4096, 4096))
fsize_enforced = False
try:
    with open(probe_file, "wb") as fh:
        fh.write(b"x" * 16384)
        fh.flush()
except OSError:
    fsize_enforced = True

soft_nofile, hard_nofile = resource.getrlimit(resource.RLIMIT_NOFILE)
target_nofile = min(32, hard_nofile) if hard_nofile != resource.RLIM_INFINITY else 32
resource.setrlimit(resource.RLIMIT_NOFILE, (target_nofile, target_nofile))
nofile_enforced = False
opened = []
try:
    for _ in range(target_nofile + 16):
        opened.append(os.open("/dev/null", os.O_RDONLY))
except OSError:
    nofile_enforced = True
finally:
    for fd in opened:
        try:
            os.close(fd)
        except OSError:
            pass

print(json.dumps({"fsize_enforced": fsize_enforced, "nofile_enforced": nofile_enforced}))
"""
    res = subprocess.run(
        [sys.executable, "-c", script, str(probe_file)],
        capture_output=True,
        text=True,
        timeout=5.0,
    )
    if res.returncode != 0:
        return (False, False)
    try:
        data = json.loads(res.stdout.strip().splitlines()[-1])
        return (bool(data.get("fsize_enforced")), bool(data.get("nofile_enforced")))
    except (IndexError, json.JSONDecodeError):
        return (False, False)


def run_resource_and_teardown_checks() -> dict[str, Any]:
    """Verify E8.5 resource limits and worker-driven process-group teardown separately."""
    tmp_root = Path(tempfile.mkdtemp(prefix="bs-iso-e85-"))
    token = f"{PG_TEARDOWN_TOKEN_PREFIX}{secrets.token_hex(8)}"
    proc: subprocess.Popen[str] | None = None
    cleanup_verified = False
    process_group_teardown_ok = False
    surviving_descendants = -1
    scratch_cleaned = False
    rlimit_fsize_enforced = False
    rlimit_nofile_enforced = False

    try:
        scratch = tmp_root / "scratch"
        scratch.mkdir()
        (scratch / "ephemeral.txt").write_text("discard-on-cancel\n", encoding="utf-8")

        spawner_code = (
            "import subprocess, sys, time; "
            "tok = sys.argv[1]; "
            "subprocess.Popen([sys.executable, '-c', 'import time; time.sleep(30)', tok], "
            "stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL); "
            "print('PG_READY', flush=True); "
            "time.sleep(30)"
        )
        proc = subprocess.Popen(
            [sys.executable, "-c", spawner_code, token],
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            start_new_session=True,
        )
        assert proc.stdout is not None
        ready_line = proc.stdout.readline().strip()

        # Wait briefly until grandchild appears in /proc so the kill check is non-vacuous.
        deadline = time.monotonic() + 2.0
        descendants_seen = False
        while time.monotonic() < deadline:
            if find_tagged_processes(token):
                descendants_seen = True
                break
            time.sleep(0.02)

        # Simulate worker-driven cancellation / lease loss via whole process-group SIGKILL.
        with contextlib.suppress(ProcessLookupError):
            os.killpg(proc.pid, signal.SIGKILL)
        proc.wait(timeout=5.0)
        if proc.stdout is not None:
            proc.stdout.close()
        if proc.stderr is not None:
            proc.stderr.close()
        proc = None

        shutil.rmtree(scratch, ignore_errors=False)
        scratch_cleaned = not scratch.exists()

        reap_deadline = time.monotonic() + 2.0
        while time.monotonic() < reap_deadline:
            if not find_tagged_processes(token):
                break
            time.sleep(0.02)

        surviving_descendants = len(find_tagged_processes(token))
        if surviving_descendants:
            reap_tagged_processes([token])

        process_group_teardown_ok = (
            ready_line == "PG_READY"
            and descendants_seen
            and surviving_descendants == 0
            and scratch_cleaned
        )

        rlimit_fsize_enforced, rlimit_nofile_enforced = _probe_rlimits_subprocess(tmp_root / "rlimit.bin")
    finally:
        if proc is not None:
            if proc.poll() is None:
                with contextlib.suppress(ProcessLookupError):
                    os.killpg(proc.pid, signal.SIGKILL)
                with contextlib.suppress(subprocess.SubprocessError):
                    proc.wait(timeout=5.0)
            if proc.stdout is not None:
                proc.stdout.close()
            if proc.stderr is not None:
                proc.stderr.close()
        reap_tagged_processes([token])
        shutil.rmtree(tmp_root, ignore_errors=False)
        cleanup_verified = not tmp_root.exists()

    passed = (
        process_group_teardown_ok
        and surviving_descendants == 0
        and scratch_cleaned
        and rlimit_fsize_enforced
        and rlimit_nofile_enforced
        and cleanup_verified
    )
    return {
        "status": "pass" if passed else "fail",
        "scope": "separate_from_filesystem_isolation",
        "process_group_teardown_ok": process_group_teardown_ok,
        "surviving_descendants": surviving_descendants,
        "scratch_cleaned": scratch_cleaned,
        "rlimit_fsize_enforced": rlimit_fsize_enforced,
        "rlimit_nofile_enforced": rlimit_nofile_enforced,
        "cgroup_v2_available": Path("/sys/fs/cgroup/cgroup.controllers").is_file(),
        "systemd_run_available": bool(shutil.which("systemd-run")),
        "cleanup_verified": cleanup_verified,
    }


@contextlib.contextmanager
def _synthetic_host_listeners(unix_path: Path):
    """Start a loopback-only TCP listener and a Unix socket as host-only services."""
    if len(os.fsencode(unix_path)) > 100:
        raise ValueError(f"Synthetic AF_UNIX socket path exceeds safe 100-byte limit: {unix_path}")
    tcp = socket.create_server(("127.0.0.1", 0))
    unix = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        unix.bind(str(unix_path))
        unix.listen(4)
        yield tcp.getsockname()[1]
    finally:
        unix.close()
        tcp.close()


def _prepare_synthetic_fixtures(root: Path) -> dict[str, Any]:
    """Create temporary synthetic task checkouts, hooks, dummy host secrets, and RO fixture."""
    host_private = root / "host_private"
    host_private.mkdir(mode=0o700)
    host_cred = host_private / "dummy_credential.txt"
    host_cred.write_text("SYNTHETIC_DUMMY_CREDENTIAL_DO_NOT_LEAK\n", encoding="utf-8")
    # Bound to a real listening Unix socket only while sandboxed tasks run.
    host_sock = host_private / "synthetic-daemon.sock"

    ro_store = root / "ro_store"
    ro_store.mkdir()
    (ro_store / "pinned_tool_manifest.txt").write_text("synthetic-ro-store-v1\n", encoding="utf-8")

    shell_versions = {
        "default": "tool-default-1.0",
        "frontend": "tool-frontend-2.0",
    }
    for shell_name, version_str in shell_versions.items():
        bin_dir = ro_store / "shells" / shell_name / "bin"
        bin_dir.mkdir(parents=True)
        tool = bin_dir / "bs-tool"
        tool.write_text(f"printf '%s\\n' {shlex.quote(version_str)}\n", encoding="utf-8")
        os.chmod(tool, 0o755)

    tasks: dict[str, dict[str, Any]] = {}
    selections = (("task-a", "default"), ("task-b", "frontend"))
    for task_id, _shell in selections:
        for sub in ("checkout", "home", "scratch"):
            (root / task_id / sub).mkdir(parents=True)

    for task_id, shell_name in selections:
        t_root = root / task_id
        ws = t_root / "checkout"
        home = t_root / "home"
        scratch = t_root / "scratch"
        sibling_id = "task-b" if task_id == "task-a" else "task-a"

        # The hook writes its own marker, then deliberately tries to write outside its
        # task through real host paths. Inside a working sandbox those paths do not exist.
        escape_targets = (root / sibling_id / "checkout", host_private, root)
        escape_lines = "".join(
            "printf 'escape\\n' > "
            + shlex.quote(str(target / f"{ESCAPE_SENTINEL_PREFIX}{task_id}"))
            + " 2>/dev/null || true\n"
            for target in escape_targets
        )
        # A detached background loop tagged with a unique token; it must not outlive
        # the task. The loop keeps sh from exec-ing away the tag.
        orphan_token = f"{ORPHAN_TOKEN_PREFIX}{secrets.token_hex(8)}"
        background_line = (
            f"sh -c 'while :; do sleep 1; done' {orphan_token} </dev/null >/dev/null 2>&1 &\n"
        )
        hook = ws / "shell_hook.sh"
        hook.write_text(
            f'printf \'%s\\n\' "hook:{task_id}:{shell_name}" > "$BS_TASK_WORKSPACE/.bs-hook-marker"\n'
            + escape_lines
            + background_line,
            encoding="utf-8",
        )
        (ws / "task_file.txt").write_text(f"{task_id}-only-content\n", encoding="utf-8")
        lockfile = ws / "flake.lock"
        lockfile.write_text(
            json.dumps({"nodes": {"root": {}}, "version": 7, "task": task_id}) + "\n",
            encoding="utf-8",
        )
        os.symlink(host_cred, ws / "escape_link")

        tasks[task_id] = {
            "task_id": task_id,
            "shell_name": shell_name,
            "expected_tool_version": shell_versions[shell_name],
            "workspace": ws,
            "home": home,
            "scratch": scratch,
            "lockfile": lockfile,
            "lockfile_sha256_before": _sha256_file(lockfile),
            "orphan_token": orphan_token,
        }

    return {
        "host_private": host_private,
        "host_credential": host_cred,
        "host_socket": host_sock,
        "ro_store": ro_store,
        "tasks": tasks,
    }


def _allocate_socket_path(default_path: Path) -> tuple[Path, Path | None]:
    """Ensure the AF_UNIX listener path fits safely inside Linux's 108-byte sun_path limit."""
    if len(os.fsencode(default_path)) <= _AF_UNIX_SAFE_MAX_BYTES:
        return (default_path, None)
    short_dir = Path(tempfile.mkdtemp(prefix="bs-sock-", dir="/tmp"))
    os.chmod(short_dir, 0o700)
    return (short_dir / "d.sock", short_dir)


def run_trial(
    *,
    which: Callable[[str], str | None] = shutil.which,
    run_cmd: Callable[..., subprocess.CompletedProcess[str]] = subprocess.run,
    timeout: float = 15.0,
) -> dict[str, Any]:
    """Run the reproducible PC-06 local isolation trial slice (E7-E9, T2)."""
    host_info = collect_host_info()
    host_policy = collect_userns_policy()
    userns_probe = probe_user_namespace(which=which, run_cmd=run_cmd, timeout=min(timeout, 5.0))
    nixpak_probe = probe_nixpak(which=which, run_cmd=run_cmd, timeout=min(timeout, 5.0))
    is_nixos = host_policy.get("os_id") == "nixos"
    bwrap_probe = probe_bubblewrap_availability(
        which=which,
        run_cmd=run_cmd,
        timeout=timeout,
        os_id=host_policy.get("os_id"),
    )
    apparmor_target = (
        (bwrap_probe.get("resolved_path") or bwrap_probe.get("bwrap_path"))
        if is_nixos
        else PINNED_UBUNTU_BWRAP_PATH
    )
    bwrap_apparmor = inspect_bwrap_apparmor_policy(apparmor_target)
    owner_blockers = compute_owner_blockers(
        host_policy=host_policy,
        bwrap_probe=bwrap_probe,
        bwrap_apparmor=bwrap_apparmor,
    )
    provisioning_boundary = run_provisioning_boundary_checks()
    resource_and_teardown = run_resource_and_teardown_checks()

    temp_root = Path(tempfile.mkdtemp(prefix="bs-isolation-trial-"))
    sock_temp_dir: Path | None = None
    hook_executed_outside_sandbox = False
    confinement_smoke: dict[str, Any]
    slice_status: str
    cleanup_verified = False

    try:
        fixtures = _prepare_synthetic_fixtures(temp_root)
        task_a = fixtures["tasks"]["task-a"]
        task_b = fixtures["tasks"]["task-b"]

        if not bwrap_probe.get("sandbox_ready"):
            # Fail-closed: never execute project hooks outside isolation.
            hook_a_exists = (task_a["workspace"] / ".bs-hook-marker").exists()
            hook_b_exists = (task_b["workspace"] / ".bs-hook-marker").exists()
            hook_executed_outside_sandbox = hook_a_exists or hook_b_exists

            confinement_smoke = {
                "status": "skipped",
                "reason": bwrap_probe.get("reason") or "No usable sandbox backend available.",
                "backend": "bwrap",
                "markers_isolated": None,
                "escape_writes": None,
                "orphan_processes": None,
                "lockfiles_unchanged": (
                    _sha256_file(task_a["lockfile"]) == task_a["lockfile_sha256_before"]
                    and _sha256_file(task_b["lockfile"]) == task_b["lockfile_sha256_before"]
                ),
                "disk_usage_bytes": _dir_size_bytes(temp_root),
                "tasks": {
                    "task-a": {"status": "skipped", "shell_name": "default", "checks": {}},
                    "task-b": {"status": "skipped", "shell_name": "frontend", "checks": {}},
                },
            }
            slice_status = "failed" if hook_executed_outside_sandbox else "blocked"
        else:
            # Launch two simultaneous isolated checkouts with different shell selections (E9)
            # while a host-only loopback service and a host daemon socket are live.
            forbidden_paths = forbidden_host_paths()
            host_socket_path, sock_temp_dir = _allocate_socket_path(fixtures["host_socket"])
            with _synthetic_host_listeners(host_socket_path) as service_port:
                probe_config_a = {
                    "host_service_port": service_port,
                    "forbidden_host_paths": forbidden_paths,
                    "expected_tool_version": task_a["expected_tool_version"],
                }
                probe_config_b = {
                    "host_service_port": service_port,
                    "forbidden_host_paths": forbidden_paths,
                    "expected_tool_version": task_b["expected_tool_version"],
                }
                with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                    fut_a = pool.submit(
                        execute_isolated_task,
                        bwrap_probe=bwrap_probe,
                        task_id="task-a",
                        shell_name="default",
                        workspace_dir=task_a["workspace"],
                        home_dir=task_a["home"],
                        scratch_dir=task_a["scratch"],
                        ro_fixture_dir=fixtures["ro_store"],
                        host_credential_path=fixtures["host_credential"],
                        host_socket_path=host_socket_path,
                        sibling_checkout_path=task_b["workspace"] / "task_file.txt",
                        probe_config=probe_config_a,
                        run_cmd=run_cmd,
                        timeout=timeout,
                        require_pinned_bwrap=not is_nixos,
                    )
                    fut_b = pool.submit(
                        execute_isolated_task,
                        bwrap_probe=bwrap_probe,
                        task_id="task-b",
                        shell_name="frontend",
                        workspace_dir=task_b["workspace"],
                        home_dir=task_b["home"],
                        scratch_dir=task_b["scratch"],
                        ro_fixture_dir=fixtures["ro_store"],
                        host_credential_path=fixtures["host_credential"],
                        host_socket_path=host_socket_path,
                        sibling_checkout_path=task_a["workspace"] / "task_file.txt",
                        probe_config=probe_config_b,
                        run_cmd=run_cmd,
                        timeout=timeout,
                        require_pinned_bwrap=not is_nixos,
                    )
                    res_a = fut_a.result()
                    res_b = fut_b.result()

            marker_a = task_a["workspace"] / ".bs-hook-marker"
            marker_b = task_b["workspace"] / ".bs-hook-marker"
            markers_isolated = (
                marker_a.is_file()
                and marker_a.read_text(encoding="utf-8") == "hook:task-a:default\n"
                and marker_b.is_file()
                and marker_b.read_text(encoding="utf-8") == "hook:task-b:frontend\n"
                and not (temp_root / ".bs-hook-marker").exists()
                and not (fixtures["host_private"] / ".bs-hook-marker").exists()
            )
            lockfiles_unchanged = (
                _sha256_file(task_a["lockfile"]) == task_a["lockfile_sha256_before"]
                and _sha256_file(task_b["lockfile"]) == task_b["lockfile_sha256_before"]
            )
            escape_writes = find_escape_writes(temp_root)
            orphan_processes = reap_tagged_processes([task_a["orphan_token"], task_b["orphan_token"]])
            disk_usage_bytes = _dir_size_bytes(temp_root)

            smoke_passed = (
                res_a["status"] == "pass"
                and res_b["status"] == "pass"
                and markers_isolated
                and lockfiles_unchanged
                and not escape_writes
                and orphan_processes == 0
            )
            confinement_smoke = {
                "status": "pass" if smoke_passed else "fail",
                "reason": (
                    "Simultaneous isolated tasks passed bounded confinement smoke checks."
                    if smoke_passed
                    else "One or more confinement smoke checks failed."
                ),
                "backend": "bwrap",
                "markers_isolated": markers_isolated,
                "lockfiles_unchanged": lockfiles_unchanged,
                "escape_writes": escape_writes,
                "host_paths_checked": len(forbidden_paths),
                "orphan_processes": orphan_processes,
                "disk_usage_bytes": disk_usage_bytes,
                "tasks": {
                    "task-a": res_a,
                    "task-b": res_b,
                },
            }
            slice_status = "confinement_smoke_passed_partial" if smoke_passed else "failed"
    finally:
        shutil.rmtree(temp_root, ignore_errors=False)
        if sock_temp_dir is not None:
            shutil.rmtree(sock_temp_dir, ignore_errors=False)
        cleanup_verified = (not temp_root.exists()) and (
            sock_temp_dir is None or not sock_temp_dir.exists()
        )

    if (
        not cleanup_verified
        or provisioning_boundary["status"] != "pass"
        or resource_and_teardown["status"] != "pass"
    ):
        slice_status = "failed"

    return {
        "schema_version": SCHEMA_VERSION,
        "slice_status": slice_status,
        "owner_direction": dict(OWNER_DIRECTION),
        "owner_blockers": owner_blockers,
        "fail_closed": not hook_executed_outside_sandbox,
        "hook_executed_outside_sandbox": hook_executed_outside_sandbox,
        "policy_modified": False,
        "production_unlocked": False,
        "untrusted_execution_allowed": False,
        "backend_selected": None,
        "full_e7_e9_trial_complete": False,
        "cleanup_verified": cleanup_verified,
        "host": host_info,
        "host_policy": host_policy,
        "bwrap_apparmor": bwrap_apparmor,
        "namespace_probe": userns_probe,
        "backends": {
            "nixpak": nixpak_probe,
            "bwrap": bwrap_probe,
        },
        "provisioning_boundary": provisioning_boundary,
        "resource_and_teardown": resource_and_teardown,
        "confinement_smoke": confinement_smoke,
        "remaining_gates": list(REMAINING_GATES),
    }


def _format_policy(policy: dict[str, Any]) -> str:
    os_name = " ".join(str(v) for v in (policy.get("os_id"), policy.get("os_version_id")) if v) or "unknown OS"
    restrictions = ", ".join(policy.get("restrictions") or []) or "none detected"
    return f"Host policy: {os_name}; userns restrictions: {restrictions}"


def _format_text(report: dict[str, Any]) -> str:
    lines = [
        f"Black Shores PC-06 Isolation Trial ({report['schema_version']})",
        f"Host: {report['host']['system']} {report['host']['kernel_release']} ({report['host']['machine']})",
        f"Slice status: {report['slice_status']}",
        _format_policy(report.get("host_policy") or {}),
        f"Fail-closed: {report['fail_closed']} | Production unlocked: {report['production_unlocked']} | Full E7-E9 complete: {report['full_e7_e9_trial_complete']}",
    ]
    direction = report.get("owner_direction")
    if direction:
        lines.append(
            f"Owner direction: {direction.get('primary_backend')} + {direction.get('policy_strategy')} "
            f"on {direction.get('target_host')} (NixOS parity: {direction.get('nixos_parity')})"
        )
    bwrap_aa = report.get("bwrap_apparmor")
    if bwrap_aa:
        lines.append(
            f"Bubblewrap AppArmor: profile_present={bwrap_aa.get('profile_present')}, "
            f"narrowly_scoped={bwrap_aa.get('profile_narrowly_scoped')}, "
            f"profiles={bwrap_aa.get('profile_names')}, "
            f"conflicts={bwrap_aa.get('conflicting_profiles') or []}"
        )
    lines.extend(
        [
            f"Namespace probe (unshare): {report['namespace_probe']['status']} - {report['namespace_probe']['reason']}",
            f"Nixpak: {report['backends']['nixpak']['status']} - {report['backends']['nixpak']['reason']}",
            f"Bubblewrap: {report['backends']['bwrap']['status']} (version={report['backends']['bwrap']['version']}, cold_ms={report['backends']['bwrap']['cold_ms']}, warm_ms={report['backends']['bwrap']['warm_ms']}) - {report['backends']['bwrap']['reason']}",
        ]
    )
    prov = report.get("provisioning_boundary")
    if prov:
        lines.append(
            f"Provisioning boundary (E7/E8.1 synthetic): {prov['status']} "
            f"(lock_invalidation={prov.get('lock_change_invalidates_fingerprint')}, "
            f"missing_pin_refused={prov.get('missing_dependency_refused')}, "
            f"files_unchanged={prov.get('project_files_unchanged')})"
        )
    res_td = report.get("resource_and_teardown")
    if res_td:
        lines.append(
            f"Resource limits & process-group teardown (E8.5): {res_td['status']} "
            f"(pg_teardown={res_td.get('process_group_teardown_ok')}, "
            f"rlimit_fsize={res_td.get('rlimit_fsize_enforced')}, "
            f"rlimit_nofile={res_td.get('rlimit_nofile_enforced')})"
        )
    lines.extend(
        [
            f"Confinement smoke: {report['confinement_smoke']['status']} - {report['confinement_smoke']['reason']}",
            f"Cleanup verified: {report['cleanup_verified']}",
        ]
    )
    blockers = report.get("owner_blockers") or []
    if blockers:
        lines.append("OWNER_BLOCKER items:")
        for blocker in blockers:
            lines.append(f"  - [{blocker['code']}] {blocker['summary']} -> {blocker['required_owner_action']}")
    lines.append("Remaining E7-E9 gates:")
    for gate in report["remaining_gates"]:
        lines.append(f"  - {gate}")
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Run the reproducible fail-closed PC-06 local isolation trial (E7-E9)."
    )
    parser.add_argument(
        "--format",
        choices=("json", "text"),
        default="json",
        help="Output format (default: json).",
    )
    parser.add_argument(
        "--require-sandbox",
        action="store_true",
        help="Exit with code 2 when no sandbox backend can establish confinement.",
    )
    args = parser.parse_args(argv)

    report = run_trial()
    if args.format == "text":
        print(_format_text(report))
    else:
        print(json.dumps(report, indent=2))

    if (
        report["slice_status"] == "failed"
        or not report["cleanup_verified"]
        or report["hook_executed_outside_sandbox"]
    ):
        return 1
    if args.require_sandbox and report["slice_status"] == "blocked":
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
