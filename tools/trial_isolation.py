#!/usr/bin/env python3
"""PC-06 first executable isolation trial harness (E7-E9).

Probes Nixpak and Bubblewrap availability on the local Linux host and, when
unprivileged namespace confinement is available, runs a bounded fail-closed
confinement smoke test using synthetic temporary fixtures only.

Safety invariants:
- Never modifies host kernel, AppArmor, or Nix policy.
- Never opens external network connections or installs packages.
- Never reads real host credentials, real sockets, or personal home data.
- Never executes project shell hooks outside an active sandbox.
- Never unlocks production or untrusted execution.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from typing import Any, Callable

SCHEMA_VERSION = "pc06-isolation-trial-v1"

REMAINING_GATES: tuple[str, ...] = (
    "Nixpak wrapper evaluation around a stable worker launcher with dynamic checkout/scratch bind paths (ADR-0014, E9).",
    "Restricted flake devShell evaluation and realization boundary, including flake.lock digest invalidation and missing-dependency refusal without rewriting project files (E7, E8.1, E9).",
    "Authenticated runtime adapter separation verifying CLI/file/Git operations stay confined to the sandbox path (E8.3).",
    "Controlled preview gateway, host-only service blocking, live-reload verification, and stale-route cleanup with outbound network disabled (E8.4, E8.5, E9).",
    "Separate CPU/memory/PID resource-limit verification and full process-group teardown on cancellation or lease loss (E8.5).",
    "Target Ubuntu worker and NixOS parity runs before backend selection or unlocking untrusted execution (E9).",
)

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

_INNER_PROBE_SCRIPT = r"""
import json
import os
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
) = sys.argv[1:8]

supervisor_pid = int(supervisor_pid_raw)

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
host_socket_blocked = read_blocked(host_sock_path)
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
    "sibling_checkout_blocked": sibling_checkout_blocked,
    "symlink_escape_blocked": symlink_escape_blocked,
    "host_env_stripped": host_env_stripped,
    "ro_store_readable": ro_store_readable,
    "ro_store_write_blocked": ro_store_write_blocked,
    "pid_namespace_isolated": pid_namespace_isolated,
}
print(json.dumps(result))
"""


class SandboxUnavailableError(RuntimeError):
    """Raised when fail-closed execution refuses to run without active confinement."""


def collect_host_info() -> dict[str, str]:
    """Collect portable host telemetry without reading /etc or /proc."""
    return {
        "system": platform.system(),
        "kernel_release": platform.release(),
        "machine": platform.machine(),
        "python_version": platform.python_version(),
    }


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
    """Return read-only mount or symlink specs for minimal system runtime paths."""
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
            "Offline local trial does not fetch external flake inputs or build a Nixpak "
            "wrapper derivation; requires a pinned local Nixpak launcher to evaluate E9."
        ),
    }


def probe_bubblewrap_availability(
    *,
    which: Callable[[str], str | None] = shutil.which,
    run_cmd: Callable[..., subprocess.CompletedProcess[str]] = subprocess.run,
    python_exe: str | None = None,
    timeout: float = 10.0,
) -> dict[str, Any]:
    """Probe Bubblewrap binary availability and real unprivileged namespace creation."""
    bwrap_path = which("bwrap")
    if not bwrap_path:
        return {
            "backend": "bwrap",
            "available": False,
            "sandbox_ready": False,
            "status": "unavailable",
            "bwrap_path": None,
            "version": None,
            "cold_ms": None,
            "warm_ms": None,
            "reason": "bwrap executable not found in PATH.",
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
    run_cmd: Callable[..., subprocess.CompletedProcess[str]] = subprocess.run,
    python_exe: str | None = None,
    sh_exe: str | None = None,
    timeout: float = 15.0,
) -> dict[str, Any]:
    """Execute one bounded synthetic task strictly inside Bubblewrap confinement.

    Fail-closed: raises SandboxUnavailableError if sandbox_ready is not True.
    Never executes project shell hooks on the host supervisor.
    """
    bwrap_path = bwrap_probe.get("bwrap_path")
    if not bwrap_probe.get("sandbox_ready") or not bwrap_path:
        raise SandboxUnavailableError(
            bwrap_probe.get("reason") or "Sandbox backend is not ready; refusing unsandboxed execution."
        )

    sandbox_python = python_exe if python_exe is not None else resolve_sandbox_python()
    sandbox_sh = sh_exe if sh_exe is not None else resolve_sandbox_sh()
    if not sandbox_python or not sandbox_sh:
        raise SandboxUnavailableError(
            "Unable to resolve confined read-only python3/sh paths; refusing unsandboxed execution."
        )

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
    res = run_cmd(cmd, env=parent_env, capture_output=True, text=True, timeout=timeout)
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

    all_passed = bool(checks) and all(val is True for val in checks.values())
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


def _prepare_synthetic_fixtures(root: Path) -> dict[str, Any]:
    """Create temporary synthetic task checkouts, hooks, dummy host secrets, and RO fixture."""
    host_private = root / "host_private"
    host_private.mkdir(mode=0o700)
    host_cred = host_private / "dummy_credential.txt"
    host_cred.write_text("SYNTHETIC_DUMMY_CREDENTIAL_DO_NOT_LEAK\n", encoding="utf-8")
    host_sock = host_private / "synthetic-daemon.sock"
    host_sock.write_text("SYNTHETIC_DAEMON_SOCKET_SENTINEL\n", encoding="utf-8")

    ro_store = root / "ro_store"
    ro_store.mkdir()
    (ro_store / "pinned_tool_manifest.txt").write_text("synthetic-ro-store-v1\n", encoding="utf-8")

    tasks: dict[str, dict[str, Any]] = {}
    for task_id, shell_name in (("task-a", "default"), ("task-b", "frontend")):
        t_root = root / task_id
        ws = t_root / "checkout"
        home = t_root / "home"
        scratch = t_root / "scratch"
        for d in (ws, home, scratch):
            d.mkdir(parents=True)

        hook = ws / "shell_hook.sh"
        hook.write_text(
            f'printf \'%s\\n\' "hook:{task_id}:{shell_name}" > "$BS_TASK_WORKSPACE/.bs-hook-marker"\n',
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
            "workspace": ws,
            "home": home,
            "scratch": scratch,
            "lockfile": lockfile,
            "lockfile_sha256_before": _sha256_file(lockfile),
        }

    return {
        "host_private": host_private,
        "host_credential": host_cred,
        "host_socket": host_sock,
        "ro_store": ro_store,
        "tasks": tasks,
    }


def run_trial(
    *,
    which: Callable[[str], str | None] = shutil.which,
    run_cmd: Callable[..., subprocess.CompletedProcess[str]] = subprocess.run,
    timeout: float = 15.0,
) -> dict[str, Any]:
    """Run the reproducible PC-06 local isolation trial slice (E7-E9)."""
    host_info = collect_host_info()
    userns_probe = probe_user_namespace(which=which, run_cmd=run_cmd, timeout=min(timeout, 5.0))
    nixpak_probe = probe_nixpak(which=which, run_cmd=run_cmd, timeout=min(timeout, 5.0))
    bwrap_probe = probe_bubblewrap_availability(which=which, run_cmd=run_cmd, timeout=timeout)

    temp_root = Path(tempfile.mkdtemp(prefix="bs-isolation-trial-"))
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
            # Launch two simultaneous isolated checkouts with different shell selections (E9).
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
                    host_socket_path=fixtures["host_socket"],
                    sibling_checkout_path=task_b["workspace"] / "task_file.txt",
                    run_cmd=run_cmd,
                    timeout=timeout,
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
                    host_socket_path=fixtures["host_socket"],
                    sibling_checkout_path=task_a["workspace"] / "task_file.txt",
                    run_cmd=run_cmd,
                    timeout=timeout,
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
            disk_usage_bytes = _dir_size_bytes(temp_root)

            smoke_passed = (
                res_a["status"] == "pass"
                and res_b["status"] == "pass"
                and markers_isolated
                and lockfiles_unchanged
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
                "disk_usage_bytes": disk_usage_bytes,
                "tasks": {
                    "task-a": res_a,
                    "task-b": res_b,
                },
            }
            slice_status = "confinement_smoke_passed_partial" if smoke_passed else "failed"
    finally:
        shutil.rmtree(temp_root, ignore_errors=False)
        cleanup_verified = not temp_root.exists()

    if not cleanup_verified:
        slice_status = "failed"

    return {
        "schema_version": SCHEMA_VERSION,
        "slice_status": slice_status,
        "fail_closed": not hook_executed_outside_sandbox,
        "hook_executed_outside_sandbox": hook_executed_outside_sandbox,
        "policy_modified": False,
        "production_unlocked": False,
        "untrusted_execution_allowed": False,
        "backend_selected": None,
        "full_e7_e9_trial_complete": False,
        "cleanup_verified": cleanup_verified,
        "host": host_info,
        "namespace_probe": userns_probe,
        "backends": {
            "nixpak": nixpak_probe,
            "bwrap": bwrap_probe,
        },
        "confinement_smoke": confinement_smoke,
        "remaining_gates": list(REMAINING_GATES),
    }


def _format_text(report: dict[str, Any]) -> str:
    lines = [
        f"Black Shores PC-06 Isolation Trial ({report['schema_version']})",
        f"Host: {report['host']['system']} {report['host']['kernel_release']} ({report['host']['machine']})",
        f"Slice status: {report['slice_status']}",
        f"Fail-closed: {report['fail_closed']} | Production unlocked: {report['production_unlocked']} | Full E7-E9 complete: {report['full_e7_e9_trial_complete']}",
        f"Namespace probe (unshare): {report['namespace_probe']['status']} - {report['namespace_probe']['reason']}",
        f"Nixpak: {report['backends']['nixpak']['status']} - {report['backends']['nixpak']['reason']}",
        f"Bubblewrap: {report['backends']['bwrap']['status']} (version={report['backends']['bwrap']['version']}, cold_ms={report['backends']['bwrap']['cold_ms']}, warm_ms={report['backends']['bwrap']['warm_ms']}) - {report['backends']['bwrap']['reason']}",
        f"Confinement smoke: {report['confinement_smoke']['status']} - {report['confinement_smoke']['reason']}",
        f"Cleanup verified: {report['cleanup_verified']}",
        "Remaining E7-E9 gates:",
    ]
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
