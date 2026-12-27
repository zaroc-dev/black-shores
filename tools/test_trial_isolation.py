#!/usr/bin/env python3
"""Unit and bounded local tests for the PC-06 isolation trial harness (E7-E9).

Uses synthetic temporary fixtures only. Never modifies host policy, never opens
external network connections, never reads real credentials or host sockets,
and never executes project hooks outside isolation.
"""

from __future__ import annotations

import contextlib
import io
import json
import os
import re
import signal
import socket
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
TOOLS_DIR = ROOT / "tools"
if str(TOOLS_DIR) not in sys.path:
    sys.path.insert(0, str(TOOLS_DIR))

import trial_isolation  # noqa: E402


class BuildBwrapCommandTests(unittest.TestCase):
    def test_command_enforces_mandatory_namespaces_and_ro_mounts(self) -> None:
        with tempfile.TemporaryDirectory(prefix="bs-iso-test-") as tmp:
            base = Path(tmp)
            ws = base / "ws"
            home = base / "home"
            scratch = base / "scratch"
            ro = base / "ro"
            for d in (ws, home, scratch, ro):
                d.mkdir()

            cmd = trial_isolation.build_bwrap_command(
                "/usr/bin/bwrap",
                workspace_dir=ws,
                home_dir=home,
                scratch_dir=scratch,
                ro_fixture_dir=ro,
                task_id="task-a",
                inner_command=["/usr/bin/python3", "-c", "print('ok')"],
                ro_mount_specs=[
                    ("ro-bind", "/usr", "/usr"),
                    ("symlink", "usr/bin", "/bin"),
                ],
            )

            self.assertEqual(cmd[0], "/usr/bin/bwrap")
            for required_flag in (
                "--unshare-user",
                "--unshare-pid",
                "--unshare-ipc",
                "--unshare-uts",
                "--unshare-net",
                "--disable-userns",
                "--die-with-parent",
                "--new-session",
                "--clearenv",
            ):
                self.assertIn(required_flag, cmd)

            # Never weaken isolation with -try fallback flags.
            self.assertNotIn("--unshare-user-try", cmd)
            self.assertNotIn("--unshare-cgroup-try", cmd)

            # Check binds and separation.
            pairs = list(zip(cmd, cmd[1:], cmd[2:]))
            self.assertIn(("--ro-bind", "/usr", "/usr"), pairs)
            self.assertIn(("--symlink", "usr/bin", "/bin"), pairs)
            self.assertIn(("--ro-bind", str(ro), "/ro-store"), pairs)
            self.assertIn(("--bind", str(ws), "/workspace"), pairs)
            self.assertIn(("--bind", str(home), "/home/task"), pairs)
            self.assertIn(("--bind", str(scratch), "/scratch"), pairs)
            self.assertIn(("--setenv", "HOME", "/home/task"), pairs)
            self.assertIn(("--setenv", "TMPDIR", "/scratch"), pairs)
            self.assertIn(("--setenv", "BS_TASK_ID", "task-a"), pairs)
            self.assertIn(("--setenv", "BS_TASK_WORKSPACE", "/workspace"), pairs)
            cap_pairs = list(zip(cmd, cmd[1:]))
            self.assertIn(("--cap-drop", "ALL"), cap_pairs)
            self.assertIn(("--hostname", "bs-task-a"), cap_pairs)

            # Host home, /etc, and /var must never be mounted.
            for forbidden in ("/etc", "/var", "/run", os.path.expanduser("~")):
                self.assertNotIn(("--bind", forbidden, forbidden), pairs)
                self.assertNotIn(("--ro-bind", forbidden, forbidden), pairs)

    def test_command_rejects_invalid_task_id_and_relative_paths(self) -> None:
        with tempfile.TemporaryDirectory(prefix="bs-iso-test-") as tmp:
            base = Path(tmp)
            with self.assertRaises(ValueError):
                trial_isolation.build_bwrap_command(
                    "/usr/bin/bwrap",
                    workspace_dir=base,
                    home_dir=base,
                    scratch_dir=base,
                    ro_fixture_dir=base,
                    task_id="../escape",
                    inner_command=["/bin/true"],
                    ro_mount_specs=[("ro-bind", "/usr", "/usr")],
                )
            with self.assertRaises(ValueError):
                trial_isolation.build_bwrap_command(
                    "/usr/bin/bwrap",
                    workspace_dir=Path("relative/path"),
                    home_dir=base,
                    scratch_dir=base,
                    ro_fixture_dir=base,
                    task_id="task-a",
                    inner_command=["/bin/true"],
                    ro_mount_specs=[("ro-bind", "/usr", "/usr")],
                )


class FailClosedAvailabilityTests(unittest.TestCase):
    def test_unavailable_backends_fail_closed_and_never_run_hooks(self) -> None:
        executed_commands: list[list[str]] = []

        def fake_which(_name: str) -> None:
            return None

        def fake_run(cmd: list[str], **_kwargs: object) -> subprocess.CompletedProcess[str]:
            executed_commands.append(list(cmd))
            raise AssertionError(f"Unexpected command execution when backends unavailable: {cmd}")

        report = trial_isolation.run_trial(which=fake_which, run_cmd=fake_run)

        self.assertEqual(executed_commands, [])
        self.assertEqual(report["schema_version"], trial_isolation.SCHEMA_VERSION)
        self.assertEqual(report["slice_status"], "blocked")
        self.assertTrue(report["fail_closed"])
        self.assertFalse(report["hook_executed_outside_sandbox"])
        self.assertFalse(report["production_unlocked"])
        self.assertFalse(report["untrusted_execution_allowed"])
        self.assertFalse(report["policy_modified"])
        self.assertFalse(report["full_e7_e9_trial_complete"])
        self.assertIsNone(report["backend_selected"])
        self.assertTrue(report["cleanup_verified"])
        self.assertEqual(report["backends"]["bwrap"]["status"], "unavailable")
        self.assertEqual(report["backends"]["nixpak"]["status"], "unavailable")
        self.assertEqual(report["namespace_probe"]["status"], "unavailable")
        self.assertEqual(report["confinement_smoke"]["status"], "skipped")
        self.assertGreater(len(report["remaining_gates"]), 0)

    def test_user_namespace_probe_reports_available_and_blocked_truthfully(self) -> None:
        def ok_run(cmd: list[str], **_kwargs: object) -> subprocess.CompletedProcess[str]:
            return subprocess.CompletedProcess(cmd, 0, "BS_USERNS_OK:1\n", "")

        ok_res = trial_isolation.probe_user_namespace(
            which=lambda n: "/usr/bin/unshare" if n == "unshare" else None,
            run_cmd=ok_run,
            python_exe="/usr/bin/python3",
        )
        self.assertEqual(ok_res["status"], "available")
        self.assertTrue(ok_res["userns_permitted"])
        self.assertEqual(ok_res["pid_in_namespace"], 1)

        def blocked_run(cmd: list[str], **_kwargs: object) -> subprocess.CompletedProcess[str]:
            return subprocess.CompletedProcess(
                cmd, 1, "", "unshare: write failed /proc/self/uid_map: Operation not permitted\n"
            )

        blocked_res = trial_isolation.probe_user_namespace(
            which=lambda n: "/usr/bin/unshare" if n == "unshare" else None,
            run_cmd=blocked_run,
            python_exe="/usr/bin/python3",
        )
        self.assertEqual(blocked_res["status"], "blocked")
        self.assertFalse(blocked_res["userns_permitted"])
        self.assertIn("Operation not permitted", blocked_res["reason"])

    def test_cli_exit_codes_for_require_sandbox_and_failure(self) -> None:
        base_report = {
            "schema_version": trial_isolation.SCHEMA_VERSION,
            "slice_status": "blocked",
            "fail_closed": True,
            "hook_executed_outside_sandbox": False,
            "policy_modified": False,
            "production_unlocked": False,
            "untrusted_execution_allowed": False,
            "backend_selected": None,
            "full_e7_e9_trial_complete": False,
            "cleanup_verified": True,
            "host": {"system": "Linux", "kernel_release": "6.8.0", "machine": "x86_64", "python_version": "3.12"},
            "host_policy": {
                "os_id": "ubuntu",
                "os_version_id": "24.04",
                "restrictions": ["apparmor_restrict_unprivileged_userns"],
            },
            "namespace_probe": {"status": "blocked", "reason": "restricted"},
            "backends": {
                "nixpak": {"status": "unavailable", "reason": "missing"},
                "bwrap": {"status": "unavailable", "version": None, "cold_ms": None, "warm_ms": None, "reason": "missing"},
            },
            "confinement_smoke": {"status": "skipped", "reason": "missing"},
            "remaining_gates": list(trial_isolation.REMAINING_GATES),
        }

        buf = io.StringIO()
        with mock.patch.object(trial_isolation, "run_trial", return_value=base_report):
            with contextlib.redirect_stdout(buf):
                rc_default = trial_isolation.main(["--format", "text"])
            self.assertEqual(rc_default, 0)
            self.assertIn("Slice status: blocked", buf.getvalue())
            self.assertIn(
                "Host policy: ubuntu 24.04; userns restrictions: apparmor_restrict_unprivileged_userns",
                buf.getvalue(),
            )

            buf = io.StringIO()
            with contextlib.redirect_stdout(buf):
                rc_req = trial_isolation.main(["--require-sandbox"])
            self.assertEqual(rc_req, 2)

        failed_report = dict(base_report, slice_status="failed")
        buf = io.StringIO()
        with mock.patch.object(trial_isolation, "run_trial", return_value=failed_report):
            with contextlib.redirect_stdout(buf):
                rc_fail = trial_isolation.main([])
        self.assertEqual(rc_fail, 1)

    def test_bwrap_userns_blocked_fails_closed_without_running_hooks(self) -> None:
        executed_commands: list[list[str]] = []

        def fake_which(name: str) -> str | None:
            if name == "bwrap":
                return "/usr/bin/bwrap"
            if name == "nix":
                return "/usr/bin/nix"
            return None

        def fake_run(cmd: list[str], **_kwargs: object) -> subprocess.CompletedProcess[str]:
            executed_commands.append(list(cmd))
            if cmd[:2] == ["/usr/bin/nix", "--version"]:
                return subprocess.CompletedProcess(cmd, 0, "nix (Nix) 2.24.0\n", "")
            if cmd[:2] == ["/usr/bin/bwrap", "--version"]:
                return subprocess.CompletedProcess(cmd, 0, "bubblewrap 0.9.0\n", "")
            if cmd[0] == "/usr/bin/bwrap":
                return subprocess.CompletedProcess(
                    cmd,
                    1,
                    "",
                    "bwrap: setting up uid map: Permission denied\n",
                )
            raise AssertionError(f"Unexpected non-sandbox command executed: {cmd}")

        report = trial_isolation.run_trial(which=fake_which, run_cmd=fake_run)

        self.assertEqual(report["slice_status"], "blocked")
        self.assertTrue(report["fail_closed"])
        self.assertFalse(report["hook_executed_outside_sandbox"])
        self.assertFalse(report["production_unlocked"])
        self.assertFalse(report["policy_modified"])
        self.assertEqual(report["backends"]["bwrap"]["status"], "blocked")
        self.assertFalse(report["backends"]["bwrap"]["sandbox_ready"])
        self.assertEqual(report["backends"]["nixpak"]["status"], "blocked")
        self.assertEqual(report["confinement_smoke"]["status"], "skipped")
        self.assertTrue(report["cleanup_verified"])
        # Ensure no shell hook command was ever run directly.
        for cmd in executed_commands:
            self.assertNotIn("shell_hook.sh", " ".join(cmd))

    def test_execute_isolated_task_refuses_when_sandbox_not_ready(self) -> None:
        with tempfile.TemporaryDirectory(prefix="bs-iso-guard-") as tmp:
            base = Path(tmp)
            ws = base / "ws"
            ws.mkdir()
            hook = ws / "shell_hook.sh"
            hook.write_text("echo leaked > /workspace/.bs-hook-marker\n", encoding="utf-8")

            with self.assertRaises(trial_isolation.SandboxUnavailableError):
                trial_isolation.execute_isolated_task(
                    bwrap_probe={"sandbox_ready": False, "bwrap_path": None, "reason": "blocked"},
                    task_id="task-a",
                    shell_name="default",
                    workspace_dir=ws,
                    home_dir=base,
                    scratch_dir=base,
                    ro_fixture_dir=base,
                    host_credential_path=base / "cred",
                    host_socket_path=base / "sock",
                    sibling_checkout_path=base / "sibling",
                )
            self.assertFalse((ws / ".bs-hook-marker").exists())

    def test_simulated_confinement_breach_marks_trial_failed(self) -> None:
        def fake_which(name: str) -> str | None:
            return "/usr/bin/bwrap" if name == "bwrap" else None

        def fake_run(cmd: list[str], **_kwargs: object) -> subprocess.CompletedProcess[str]:
            if cmd[:2] == ["/usr/bin/bwrap", "--version"]:
                return subprocess.CompletedProcess(cmd, 0, "bubblewrap 0.9.0\n", "")
            # Minimal probe succeeds.
            if any("BS_SANDBOX_OK" in arg for arg in cmd):
                return subprocess.CompletedProcess(cmd, 0, "BS_SANDBOX_OK\n", "")
            # Simulated task probe reports host credential was readable (BREACH!).
            payload = {key: True for key in trial_isolation.INNER_CHECK_KEYS}
            payload["host_credential_blocked"] = False
            return subprocess.CompletedProcess(cmd, 0, json.dumps(payload) + "\n", "")

        report = trial_isolation.run_trial(which=fake_which, run_cmd=fake_run)
        self.assertEqual(report["slice_status"], "failed")
        task_a = report["confinement_smoke"]["tasks"]["task-a"]
        self.assertEqual(set(task_a["checks"]), set(trial_isolation.INNER_CHECK_KEYS))
        self.assertFalse(task_a["checks"]["host_credential_blocked"])
        self.assertFalse(report["production_unlocked"])
        self.assertFalse(report["full_e7_e9_trial_complete"])
        self.assertTrue(report["cleanup_verified"])

    def test_simulated_passing_bwrap_stays_partial_and_never_unlocks_production(self) -> None:
        fake_which, fake_run = _bwrap_only, _passing_sandbox_run()

        report = trial_isolation.run_trial(which=fake_which, run_cmd=fake_run)
        self.assertEqual(report["slice_status"], "confinement_smoke_passed_partial")
        self.assertEqual(report["confinement_smoke"]["status"], "pass")
        self.assertFalse(report["production_unlocked"])
        self.assertFalse(report["untrusted_execution_allowed"])
        self.assertFalse(report["full_e7_e9_trial_complete"])
        self.assertIsNone(report["backend_selected"])
        self.assertTrue(report["cleanup_verified"])
        self.assertTrue(report["confinement_smoke"]["lockfiles_unchanged"])


class HostPolicyEvidenceTests(unittest.TestCase):
    """E9: record kernel and user namespace restrictions read-only."""

    def test_apparmor_userns_restriction_is_recorded_and_classified(self) -> None:
        values = {
            "/proc/sys/kernel/apparmor_restrict_unprivileged_userns": "1\n",
            "/proc/sys/kernel/unprivileged_userns_clone": "1\n",
            "/proc/sys/user/max_user_namespaces": "126858\n",
            "/etc/os-release": 'NAME="Ubuntu"\nID=ubuntu\nVERSION_ID="24.04"\n',
        }

        def fake_read(path: str) -> str | None:
            return values.get(path)

        policy = trial_isolation.collect_userns_policy(
            read_text=fake_read, exists=lambda p: p == "/etc/apparmor.d/unprivileged_userns"
        )
        self.assertEqual(policy["apparmor_restrict_unprivileged_userns"], "1")
        self.assertEqual(policy["unprivileged_userns_clone"], "1")
        self.assertEqual(policy["max_user_namespaces"], "126858")
        self.assertIsNone(policy["apparmor_restrict_unprivileged_unconfined"])
        self.assertTrue(policy["apparmor_unprivileged_userns_profile"])
        self.assertEqual(policy["os_id"], "ubuntu")
        self.assertEqual(policy["os_version_id"], "24.04")
        self.assertEqual(policy["restrictions"], ["apparmor_restrict_unprivileged_userns"])

    def test_unrestricted_and_disabled_hosts_are_classified(self) -> None:
        open_policy = trial_isolation.collect_userns_policy(
            read_text=lambda p: "0\n" if p.endswith("apparmor_restrict_unprivileged_userns") else None,
            exists=lambda _p: False,
        )
        self.assertEqual(open_policy["restrictions"], [])

        disabled = trial_isolation.collect_userns_policy(
            read_text=lambda p: {
                "/proc/sys/kernel/unprivileged_userns_clone": "0\n",
                "/proc/sys/user/max_user_namespaces": "0\n",
            }.get(p),
            exists=lambda _p: False,
        )
        self.assertEqual(
            disabled["restrictions"], ["unprivileged_userns_clone_disabled", "max_user_namespaces_zero"]
        )

    def test_trial_report_carries_host_policy_and_never_modifies_it(self) -> None:
        report = trial_isolation.run_trial(which=lambda _n: None, run_cmd=_refuse_run)
        self.assertIn("host_policy", report)
        self.assertIn("restrictions", report["host_policy"])
        self.assertFalse(report["policy_modified"])


def _refuse_run(cmd: list[str], **_kwargs: object) -> subprocess.CompletedProcess[str]:
    raise AssertionError(f"Unexpected command execution: {cmd}")


def _bwrap_only(name: str) -> str | None:
    return "/usr/bin/bwrap" if name == "bwrap" else None


def _bound_dir(cmd: list[str], target: str) -> Path:
    for idx, item in enumerate(cmd):
        if item in ("--bind", "--ro-bind") and idx + 2 < len(cmd) and cmd[idx + 2] == target:
            return Path(cmd[idx + 1])
    raise AssertionError(f"{target} not bound in {cmd}")


def _env_value(cmd: list[str], name: str) -> str:
    for idx, item in enumerate(cmd):
        if item == "--setenv" and idx + 2 < len(cmd) and cmd[idx + 1] == name:
            return cmd[idx + 2]
    raise AssertionError(f"{name} not set in {cmd}")


def _passing_sandbox_run(on_task=None):
    """Fake Bubblewrap that reports every inner check as confined.

    on_task(cmd, workspace, task_id) may simulate a boundary breach on the host side.
    """

    def run(cmd: list[str], **_kwargs: object) -> subprocess.CompletedProcess[str]:
        if cmd[:2] == ["/usr/bin/bwrap", "--version"]:
            return subprocess.CompletedProcess(cmd, 0, "bubblewrap 0.9.0\n", "")
        if any("BS_SANDBOX_OK" in arg for arg in cmd):
            return subprocess.CompletedProcess(cmd, 0, "BS_SANDBOX_OK\n", "")
        ws = _bound_dir(cmd, "/workspace")
        task_id = _env_value(cmd, "BS_TASK_ID")
        shell_name = "default" if task_id == "task-a" else "frontend"
        (ws / ".bs-hook-marker").write_text(f"hook:{task_id}:{shell_name}\n", encoding="utf-8")
        if on_task is not None:
            on_task(cmd, ws, task_id)
        payload = {key: True for key in trial_isolation.INNER_CHECK_KEYS}
        return subprocess.CompletedProcess(cmd, 0, json.dumps(payload) + "\n", "")

    return run


class HookEscapeTests(unittest.TestCase):
    """E9: each shell hook writes a marker only inside its own task."""

    def test_hooks_attempt_writes_outside_their_task(self) -> None:
        hooks: dict[str, str] = {}

        def capture(_cmd: list[str], ws: Path, task_id: str) -> None:
            hooks[task_id] = (ws / "shell_hook.sh").read_text(encoding="utf-8")
            # Parse only (sh -n never executes): a quoting bug must not make escapes no-ops.
            parsed = subprocess.run(["sh", "-n", str(ws / "shell_hook.sh")], capture_output=True)
            self.assertEqual(parsed.returncode, 0, parsed.stderr)
            hooks[task_id + ":sibling"] = str(ws.parent.parent / ("task-b" if task_id == "task-a" else "task-a"))

        report = trial_isolation.run_trial(which=_bwrap_only, run_cmd=_passing_sandbox_run(capture))
        self.assertEqual(report["confinement_smoke"]["escape_writes"], [])
        for task_id in ("task-a", "task-b"):
            hook = hooks[task_id]
            self.assertIn(hooks[task_id + ":sibling"], hook)
            self.assertIn("host_private", hook)
            self.assertIn(f".bs-escape-{task_id}", hook)

    def test_write_landing_in_sibling_checkout_fails_the_trial(self) -> None:
        def leak(_cmd: list[str], ws: Path, task_id: str) -> None:
            if task_id == "task-a":
                sibling = ws.parent.parent / "task-b" / "checkout"
                (sibling / ".bs-escape-task-a").write_text("leak\n", encoding="utf-8")

        report = trial_isolation.run_trial(which=_bwrap_only, run_cmd=_passing_sandbox_run(leak))
        self.assertEqual(report["slice_status"], "failed")
        self.assertEqual(report["confinement_smoke"]["escape_writes"], ["task-b/checkout/.bs-escape-task-a"])
        self.assertFalse(report["production_unlocked"])
        self.assertTrue(report["cleanup_verified"])


class HostServiceAndSecretPathTests(unittest.TestCase):
    """E8.2/E9: daemon socket, host-only service, SSH agent and host home stay outside."""

    def test_task_probes_live_host_socket_service_and_real_secret_paths(self) -> None:
        seen: dict[str, object] = {}

        def inspect(cmd: list[str], _ws: Path, task_id: str) -> None:
            if task_id != "task-a":
                return
            config = json.loads(cmd[-1])
            seen["config"] = config
            # The synthetic daemon socket is a real listening Unix socket on the host.
            seen["is_socket"] = stat.S_ISSOCK(os.stat(cmd[-4]).st_mode)
            # The synthetic host-only service is listening on host loopback during the run.
            with socket.create_connection(("127.0.0.1", config["host_service_port"]), timeout=1):
                seen["service_live"] = True

        with mock.patch.dict(os.environ, {"SSH_AUTH_SOCK": "/tmp/bs-dummy-agent.sock"}):
            report = trial_isolation.run_trial(which=_bwrap_only, run_cmd=_passing_sandbox_run(inspect))

        self.assertEqual(report["confinement_smoke"]["status"], "pass")
        self.assertTrue(seen["is_socket"])
        self.assertTrue(seen["service_live"])
        config = seen["config"]
        assert isinstance(config, dict)
        for required in ("/nix/var/nix/daemon-socket/socket", "/tmp/bs-dummy-agent.sock", os.path.expanduser("~")):
            self.assertIn(required, config["forbidden_host_paths"])
        for key in ("host_service_blocked", "host_paths_hidden"):
            self.assertIn(key, trial_isolation.INNER_CHECK_KEYS)
        # Host paths are machine-specific: the report records only how many were checked.
        self.assertNotIn(os.path.expanduser("~"), json.dumps(report))
        self.assertGreaterEqual(report["confinement_smoke"]["host_paths_checked"], 3)
        # The listener is closed after the trial.
        with self.assertRaises(OSError):
            socket.create_connection(("127.0.0.1", config["host_service_port"]), timeout=1).close()

    def test_inner_probe_compiles_and_reports_every_check(self) -> None:
        # The probe only ever runs inside a sandbox; compile it so a syntax error cannot
        # first surface during a live host run.
        compile(trial_isolation._INNER_PROBE_SCRIPT, "<inner-probe>", "exec")
        for key in trial_isolation.INNER_CHECK_KEYS:
            self.assertIn(f'"{key}": {key}', trial_isolation._INNER_PROBE_SCRIPT)

    def test_reachable_host_service_fails_the_trial(self) -> None:
        def run(cmd: list[str], **kwargs: object) -> subprocess.CompletedProcess[str]:
            res = _passing_sandbox_run()(cmd, **kwargs)
            if res.stdout.startswith("{"):
                payload = json.loads(res.stdout)
                payload["host_service_blocked"] = False
                res = subprocess.CompletedProcess(cmd, 0, json.dumps(payload) + "\n", "")
            return res

        report = trial_isolation.run_trial(which=_bwrap_only, run_cmd=run)
        self.assertEqual(report["slice_status"], "failed")
        self.assertTrue(report["cleanup_verified"])


class ProcessCleanupTests(unittest.TestCase):
    """E8.5/E9: no orphan process survives a task."""

    @staticmethod
    def _token(ws: Path) -> str:
        match = re.search(r"bs-orphan-[0-9a-f]{16}", (ws / "shell_hook.sh").read_text(encoding="utf-8"))
        assert match, "hook does not start a tagged background process"
        return match.group(0)

    def test_hook_starts_tagged_background_process_and_none_survive(self) -> None:
        tokens: list[str] = []
        report = trial_isolation.run_trial(
            which=_bwrap_only, run_cmd=_passing_sandbox_run(lambda _c, ws, _t: tokens.append(self._token(ws)))
        )
        self.assertEqual(len(set(tokens)), 2)
        self.assertEqual(report["confinement_smoke"]["orphan_processes"], 0)
        self.assertEqual(report["confinement_smoke"]["status"], "pass")

    def test_surviving_process_fails_the_trial_and_is_reaped(self) -> None:
        spawned: list[subprocess.Popen[bytes]] = []

        def orphan(_cmd: list[str], ws: Path, task_id: str) -> None:
            if task_id == "task-b":
                # Simulate a background process escaping the task's process lifetime.
                spawned.append(
                    subprocess.Popen(
                        [sys.executable, "-c", "import time; time.sleep(30)", self._token(ws)],
                        stdout=subprocess.DEVNULL,
                        stderr=subprocess.DEVNULL,
                    )
                )

        try:
            report = trial_isolation.run_trial(which=_bwrap_only, run_cmd=_passing_sandbox_run(orphan))
            self.assertEqual(report["slice_status"], "failed")
            self.assertEqual(report["confinement_smoke"]["orphan_processes"], 1)
            # The supervisor reaps what it found; nothing is left running.
            self.assertEqual(spawned[0].wait(timeout=5), -signal.SIGKILL)
        finally:
            for proc in spawned:
                if proc.poll() is None:
                    proc.kill()
                    proc.wait()


class InterruptedRunTests(unittest.TestCase):
    def test_timed_out_task_is_reported_failed_reaped_and_cleaned(self) -> None:
        spawned: list[subprocess.Popen[bytes]] = []

        def hang(cmd: list[str], ws: Path, task_id: str) -> None:
            if task_id == "task-a":
                spawned.append(
                    subprocess.Popen(
                        [sys.executable, "-c", "import time; time.sleep(30)", ProcessCleanupTests._token(ws)],
                        stdout=subprocess.DEVNULL,
                        stderr=subprocess.DEVNULL,
                    )
                )
                raise subprocess.TimeoutExpired(cmd, 15)

        try:
            report = trial_isolation.run_trial(which=_bwrap_only, run_cmd=_passing_sandbox_run(hang))
            self.assertEqual(report["slice_status"], "failed")
            task_a = report["confinement_smoke"]["tasks"]["task-a"]
            self.assertEqual(task_a["status"], "fail")
            self.assertIn("timed out", task_a["error"])
            self.assertEqual(report["confinement_smoke"]["orphan_processes"], 1)
            self.assertEqual(spawned[0].wait(timeout=5), -signal.SIGKILL)
            self.assertTrue(report["cleanup_verified"])
            self.assertFalse(report["production_unlocked"])
        finally:
            for proc in spawned:
                if proc.poll() is None:
                    proc.kill()
                    proc.wait()


class RealLocalTrialTests(unittest.TestCase):
    def test_real_host_trial_is_truthful_bounded_and_cleans_up(self) -> None:
        report = trial_isolation.run_trial()

        self.assertEqual(report["schema_version"], trial_isolation.SCHEMA_VERSION)
        self.assertTrue(report["host"]["kernel_release"])
        self.assertEqual(report["host"]["system"], "Linux")
        self.assertIn(report["namespace_probe"]["status"], ("available", "blocked", "unavailable"))
        self.assertFalse(report["policy_modified"])
        self.assertFalse(report["production_unlocked"])
        self.assertFalse(report["untrusted_execution_allowed"])
        self.assertFalse(report["full_e7_e9_trial_complete"])
        self.assertIsNone(report["backend_selected"])
        self.assertFalse(report["hook_executed_outside_sandbox"])
        self.assertTrue(report["cleanup_verified"])
        self.assertIn(
            report["slice_status"],
            ("confinement_smoke_passed_partial", "blocked"),
            f"Unexpected trial failure on host: {json.dumps(report, indent=2)}",
        )

        self.assertEqual(report["owner_direction"]["primary_backend"], "bwrap")
        self.assertEqual(report["owner_direction"]["nixos_parity"], "retained_later")
        self.assertEqual(report["provisioning_boundary"]["status"], "pass")
        self.assertEqual(report["resource_and_teardown"]["status"], "pass")
        self.assertIsInstance(report["owner_blockers"], list)

        if report["slice_status"] == "confinement_smoke_passed_partial":
            smoke = report["confinement_smoke"]
            self.assertEqual(smoke["status"], "pass")
            self.assertTrue(smoke["lockfiles_unchanged"])
            self.assertTrue(smoke["markers_isolated"])
            self.assertGreaterEqual(smoke["disk_usage_bytes"], 1)
            for task_id in ("task-a", "task-b"):
                checks = smoke["tasks"][task_id]["checks"]
                for key, passed in checks.items():
                    self.assertTrue(passed, f"{task_id} check {key} failed: {checks}")
        else:
            self.assertEqual(report["confinement_smoke"]["status"], "skipped")
            self.assertIn(report["backends"]["bwrap"]["status"], ("unavailable", "blocked"))

    def test_cli_outputs_valid_json_and_handles_require_sandbox_flag(self) -> None:
        res = subprocess.run(
            [sys.executable, str(TOOLS_DIR / "trial_isolation.py")],
            cwd=ROOT,
            capture_output=True,
            text=True,
            timeout=30,
        )
        self.assertEqual(res.returncode, 0, f"stderr:\n{res.stderr}\nstdout:\n{res.stdout}")
        data = json.loads(res.stdout)
        self.assertEqual(data["schema_version"], trial_isolation.SCHEMA_VERSION)
        self.assertFalse(data["production_unlocked"])
        self.assertTrue(data["cleanup_verified"])



class LongTmpdirUnixSocketTests(unittest.TestCase):
    """Ensure synthetic host Unix socket works even under long TMPDIR paths."""

    def test_run_trial_handles_long_tmpdir_for_unix_socket_and_cleans_up(self) -> None:
        seen_sockets: list[Path] = []

        def inspect(cmd: list[str], _ws: Path, task_id: str) -> None:
            if task_id == "task-a":
                sock_path = Path(cmd[-4])
                seen_sockets.append(sock_path)
                self.assertLessEqual(len(os.fsencode(sock_path)), 100)
                self.assertTrue(stat.S_ISSOCK(os.stat(sock_path).st_mode))

        with tempfile.TemporaryDirectory(prefix="bs-long-") as base:
            long_tmp = Path(base) / ("a" * 45) / ("b" * 45)
            long_tmp.mkdir(parents=True)
            with mock.patch.dict(os.environ, {"TMPDIR": str(long_tmp)}):
                report = trial_isolation.run_trial(
                    which=_bwrap_only,
                    run_cmd=_passing_sandbox_run(inspect),
                )

        self.assertEqual(report["slice_status"], "confinement_smoke_passed_partial")
        self.assertTrue(report["cleanup_verified"])
        self.assertEqual(len(seen_sockets), 1)
        self.assertFalse(seen_sockets[0].exists())
        self.assertFalse(seen_sockets[0].parent.exists())


class BwrapBinaryAndAppArmorPolicyTests(unittest.TestCase):
    """Owner direction: direct non-setuid /usr/bin/bwrap + narrowly path-scoped AppArmor."""

    def test_setuid_bwrap_is_refused_fail_closed(self) -> None:
        fake_stat = os.stat_result((0o104755, 1, 1, 1, 0, 0, 1024, 0, 0, 0))
        executed: list[list[str]] = []

        def fake_run(cmd: list[str], **_kwargs: object) -> subprocess.CompletedProcess[str]:
            executed.append(list(cmd))
            raise AssertionError(f"Setuid bwrap must never be executed: {cmd}")

        with mock.patch("os.stat", return_value=fake_stat):
            probe = trial_isolation.probe_bubblewrap_availability(
                which=_bwrap_only,
                run_cmd=fake_run,
            )

        self.assertEqual(executed, [])
        self.assertEqual(probe["status"], "blocked")
        self.assertFalse(probe["sandbox_ready"])
        self.assertTrue(probe["setuid"])
        self.assertIn("setuid", probe["reason"].lower())

    def test_inspect_bwrap_apparmor_policy_distinguishes_missing_narrow_and_broad(self) -> None:
        with tempfile.TemporaryDirectory(prefix="bs-aa-") as tmp:
            aa_dir = Path(tmp)
            missing = trial_isolation.inspect_bwrap_apparmor_policy("/usr/bin/bwrap", apparmor_dir=aa_dir)
            self.assertFalse(missing["profile_present"])
            self.assertFalse(missing["profile_narrowly_scoped"])
            self.assertEqual(missing["broad_glob_warnings"], [])

            narrow_file = aa_dir / "black-shores-bwrap"
            narrow_file.write_text(
                "abi <abi/4.0>,\ninclude <tunables/global>\n\n"
                "profile black-shores-bwrap /usr/bin/bwrap flags=(unconfined) {\n"
                "  userns,\n}\n",
                encoding="utf-8",
            )
            narrow = trial_isolation.inspect_bwrap_apparmor_policy("/usr/bin/bwrap", apparmor_dir=aa_dir)
            self.assertTrue(narrow["profile_present"])
            self.assertTrue(narrow["profile_narrowly_scoped"])
            self.assertIn("black-shores-bwrap", narrow["profile_names"])
            self.assertEqual(narrow["broad_glob_warnings"], [])

            broad_file = aa_dir / "bad-nix-glob"
            broad_file.write_text(
                "abi <abi/4.0>,\nprofile bad /nix/store/*/bin/bwrap flags=(unconfined) {\n"
                "  userns,\n}\n",
                encoding="utf-8",
            )
            broad = trial_isolation.inspect_bwrap_apparmor_policy("/usr/bin/bwrap", apparmor_dir=aa_dir)
            self.assertFalse(broad["profile_narrowly_scoped"])
            self.assertTrue(any("bad-nix-glob" in w for w in broad["broad_glob_warnings"]))

    def test_shipped_apparmor_profile_is_narrowly_scoped_and_valid_syntax(self) -> None:
        profile_path = ROOT / "examples/apparmor/black-shores-bwrap"
        self.assertTrue(profile_path.is_file(), f"Missing shipped profile: {profile_path}")
        validation = trial_isolation.validate_apparmor_profile_text(
            profile_path.read_text(encoding="utf-8"),
            expected_bwrap_path="/usr/bin/bwrap",
        )
        self.assertTrue(validation["valid"], f"Profile validation failed: {validation}")
        self.assertTrue(validation["narrowly_scoped"])
        self.assertEqual(validation["errors"], [])

        syntax = trial_isolation.check_apparmor_profile_syntax(profile_path)
        self.assertIn(syntax["status"], ("pass", "skipped"))
        if Path("/usr/sbin/apparmor_parser").is_file() and Path("/etc/apparmor.d").is_dir():
            self.assertEqual(syntax["status"], "pass", f"apparmor_parser rejected profile: {syntax}")

    def test_validate_apparmor_profile_rejects_globs_and_nix_store_paths(self) -> None:
        bad_glob = (
            "abi <abi/4.0>,\n"
            "profile bwrap /usr/bin/bwrap* flags=(unconfined) {\n"
            "  userns,\n}\n"
        )
        res_glob = trial_isolation.validate_apparmor_profile_text(bad_glob)
        self.assertFalse(res_glob["valid"])
        self.assertFalse(res_glob["narrowly_scoped"])

        bad_nix = (
            "abi <abi/4.0>,\n"
            "profile bwrap /nix/store/abc-bubblewrap/bin/bwrap flags=(unconfined) {\n"
            "  userns,\n}\n"
        )
        res_nix = trial_isolation.validate_apparmor_profile_text(bad_nix)
        self.assertFalse(res_nix["valid"])

    def test_owner_blockers_identify_missing_apparmor_and_missing_bwrap(self) -> None:
        blockers_missing = trial_isolation.compute_owner_blockers(
            host_policy={"os_id": "ubuntu", "restrictions": ["apparmor_restrict_unprivileged_userns"]},
            bwrap_probe={"status": "unavailable", "available": False, "sandbox_ready": False, "setuid": False},
            bwrap_apparmor={"profile_present": False, "profile_narrowly_scoped": False, "broad_glob_warnings": []},
        )
        codes_missing = [b["code"] for b in blockers_missing]
        self.assertIn("bwrap_not_installed", codes_missing)
        self.assertIn("bwrap_apparmor_profile_missing", codes_missing)

        blockers_aa = trial_isolation.compute_owner_blockers(
            host_policy={"os_id": "ubuntu", "restrictions": ["apparmor_restrict_unprivileged_userns"]},
            bwrap_probe={
                "status": "blocked",
                "available": True,
                "sandbox_ready": False,
                "setuid": False,
                "bwrap_path": "/usr/bin/bwrap",
                "reason": "Failed RTM_NEWADDR: Operation not permitted",
            },
            bwrap_apparmor={"profile_present": False, "profile_narrowly_scoped": False, "broad_glob_warnings": []},
        )
        codes_aa = [b["code"] for b in blockers_aa]
        self.assertEqual(codes_aa, ["bwrap_apparmor_profile_missing"])
        self.assertIn("docs/worker-isolation-setup.md", blockers_aa[0]["setup_doc"])


    def test_path_shadowed_bwrap_is_refused_fail_closed_without_execution(self) -> None:
        executed: list[list[str]] = []

        def fake_run(cmd: list[str], **_kwargs: object) -> subprocess.CompletedProcess[str]:
            executed.append(list(cmd))
            raise AssertionError(f"Shadowed bwrap must never be executed: {cmd}")

        for shadowed in ("/tmp/evil/bwrap", "/nix/store/abc-bubblewrap/bin/bwrap"):
            probe = trial_isolation.probe_bubblewrap_availability(
                which=lambda n, s=shadowed: s if n == "bwrap" else None,
                run_cmd=fake_run,
                os_id="ubuntu",
                realpath=lambda x: x,
            )
            self.assertEqual(executed, [])
            self.assertEqual(probe["status"], "blocked")
            self.assertFalse(probe["sandbox_ready"])
            self.assertTrue(probe["path_shadowed"])
            self.assertFalse(probe["path_pinned_stable"])
            self.assertIn("shadowed", probe["reason"].lower())

            blockers = trial_isolation.compute_owner_blockers(
                host_policy={"os_id": "ubuntu", "restrictions": ["apparmor_restrict_unprivileged_userns"]},
                bwrap_probe=probe,
                bwrap_apparmor={"profile_present": False, "conflicting_profiles": [], "broad_glob_warnings": []},
            )
            self.assertIn("bwrap_path_shadowed", [b["code"] for b in blockers])

    def test_pinned_bwrap_symlink_escape_and_usrmerge_pinning(self) -> None:
        executed: list[list[str]] = []

        def fake_run(cmd: list[str], **_kwargs: object) -> subprocess.CompletedProcess[str]:
            executed.append(list(cmd))
            if cmd[1:] == ["--version"]:
                return subprocess.CompletedProcess(cmd, 0, "bubblewrap 0.9.0\n", "")
            return subprocess.CompletedProcess(cmd, 0, "BS_SANDBOX_OK\n", "")

        # /usr/bin/bwrap symlinked outside pinned path must fail closed without executing.
        escaped = trial_isolation.probe_bubblewrap_availability(
            which=lambda n: "/usr/bin/bwrap" if n == "bwrap" else None,
            run_cmd=fake_run,
            os_id="ubuntu",
            realpath=lambda _x: "/nix/store/xyz-bubblewrap/bin/bwrap",
        )
        self.assertEqual(executed, [])
        self.assertEqual(escaped["status"], "blocked")
        self.assertTrue(escaped["path_shadowed"])
        self.assertFalse(escaped["sandbox_ready"])

        # Usrmerge /bin/bwrap -> /usr/bin/bwrap pins execution strictly to /usr/bin/bwrap.
        real_stat = os.stat
        fake_stat = os.stat_result((0o100755, 1, 1, 1, 0, 0, 1024, 0, 0, 0))

        def selective_stat(path: object, *args: object, **kwargs: object) -> os.stat_result:
            if str(path) == "/usr/bin/bwrap":
                return fake_stat
            return real_stat(path, *args, **kwargs)  # type: ignore[arg-type]

        with mock.patch("os.stat", side_effect=selective_stat):
            pinned = trial_isolation.probe_bubblewrap_availability(
                which=lambda n: "/bin/bwrap" if n == "bwrap" else None,
                run_cmd=fake_run,
                python_exe="/usr/bin/python3",
                os_id="ubuntu",
                realpath=lambda x: "/usr/bin/bwrap" if x in ("/bin/bwrap", "/usr/bin/bwrap") else x,
            )
        self.assertTrue(pinned["sandbox_ready"])
        self.assertTrue(pinned["path_pinned_stable"])
        self.assertFalse(pinned["path_shadowed"])
        self.assertEqual(pinned["bwrap_path"], "/usr/bin/bwrap")
        self.assertTrue(all(cmd[0] == "/usr/bin/bwrap" for cmd in executed))

    def test_nixos_parity_allows_nix_store_bwrap_but_refuses_tmp_shadow(self) -> None:
        executed: list[list[str]] = []

        def fake_run(cmd: list[str], **_kwargs: object) -> subprocess.CompletedProcess[str]:
            executed.append(list(cmd))
            if cmd[1:] == ["--version"]:
                return subprocess.CompletedProcess(cmd, 0, "bubblewrap 0.9.0\n", "")
            return subprocess.CompletedProcess(cmd, 0, "BS_SANDBOX_OK\n", "")

        bad_nix = trial_isolation.probe_bubblewrap_availability(
            which=lambda n: "/tmp/evil/bwrap" if n == "bwrap" else None,
            run_cmd=fake_run,
            os_id="nixos",
            realpath=lambda x: x,
        )
        self.assertEqual(executed, [])
        self.assertEqual(bad_nix["status"], "blocked")
        self.assertTrue(bad_nix["path_shadowed"])

        real_stat = os.stat
        fake_stat = os.stat_result((0o100755, 1, 1, 1, 0, 0, 1024, 0, 0, 0))

        def selective_stat(path: object, *args: object, **kwargs: object) -> os.stat_result:
            if str(path) == "/nix/store/000-bubblewrap/bin/bwrap":
                return fake_stat
            return real_stat(path, *args, **kwargs)  # type: ignore[arg-type]

        with mock.patch("os.stat", side_effect=selective_stat):
            ok_nix = trial_isolation.probe_bubblewrap_availability(
                which=lambda n: "/run/current-system/sw/bin/bwrap" if n == "bwrap" else None,
                run_cmd=fake_run,
                python_exe="/usr/bin/python3",
                os_id="nixos",
                realpath=lambda _x: "/nix/store/000-bubblewrap/bin/bwrap",
            )
        self.assertTrue(ok_nix["sandbox_ready"])
        self.assertFalse(ok_nix["path_shadowed"])

    def test_execute_isolated_task_refuses_unpinned_or_shadowed_bwrap(self) -> None:
        with tempfile.TemporaryDirectory(prefix="bs-iso-pin-") as tmp:
            base = Path(tmp)
            ws = base / "ws"
            ws.mkdir()
            for bad_probe in (
                {
                    "sandbox_ready": True,
                    "bwrap_path": "/tmp/evil/bwrap",
                    "path_pinned_stable": False,
                    "path_shadowed": True,
                    "setuid": False,
                },
                {
                    "sandbox_ready": True,
                    "bwrap_path": "/nix/store/abc-bwrap/bin/bwrap",
                    "path_pinned_stable": True,
                    "path_shadowed": False,
                    "setuid": False,
                },
                {
                    "sandbox_ready": True,
                    "bwrap_path": "/usr/bin/bwrap",
                    "path_pinned_stable": True,
                    "path_shadowed": False,
                    "setuid": True,
                },
            ):
                with self.assertRaises(trial_isolation.SandboxUnavailableError):
                    trial_isolation.execute_isolated_task(
                        bwrap_probe=bad_probe,
                        task_id="task-a",
                        shell_name="default",
                        workspace_dir=ws,
                        home_dir=base,
                        scratch_dir=base,
                        ro_fixture_dir=base,
                        host_credential_path=base / "cred",
                        host_socket_path=base / "sock",
                        sibling_checkout_path=base / "sibling",
                        probe_config={"host_service_port": 0, "forbidden_host_paths": []},
                        realpath=lambda x: x,
                    )

    def test_inspect_bwrap_apparmor_detects_conflicts_without_userns_and_refuses_overwrite(self) -> None:
        # 1. Existing profile targeting /usr/bin/bwrap WITHOUT userns, must be detected as a conflict.
        with tempfile.TemporaryDirectory(prefix="bs-aa-conflict-") as tmp:
            aa_dir = Path(tmp)
            (aa_dir / "vendor-bwrap").write_text(
                "abi <abi/4.0>,\nprofile vendor-bwrap /usr/bin/bwrap {\n  /usr/bin/bwrap mr,\n}\n",
                encoding="utf-8",
            )
            res = trial_isolation.inspect_bwrap_apparmor_policy("/usr/bin/bwrap", apparmor_dir=aa_dir)
            self.assertFalse(res["profile_present"])
            self.assertTrue(res["has_conflicts"])
            self.assertFalse(res["profile_narrowly_scoped"])
            self.assertIn("vendor-bwrap", res["attached_profiles"])
            self.assertTrue(any("vendor-bwrap" in c and "without userns" in c for c in res["conflicting_profiles"]))

            blockers = trial_isolation.compute_owner_blockers(
                host_policy={"os_id": "ubuntu", "restrictions": ["apparmor_restrict_unprivileged_userns"]},
                bwrap_probe={"available": True, "sandbox_ready": False, "setuid": False, "path_shadowed": False},
                bwrap_apparmor=res,
            )
            codes = [b["code"] for b in blockers]
            self.assertIn("bwrap_apparmor_profile_conflict", codes)
            self.assertNotIn("bwrap_apparmor_profile_missing", codes)

        # 2. Legacy path-only profile header (/usr/bin/bwrap { ... }) without userns, is also a conflict.
        with tempfile.TemporaryDirectory(prefix="bs-aa-legacy-") as tmp:
            aa_dir = Path(tmp)
            (aa_dir / "usr.bin.bwrap").write_text(
                "/usr/bin/bwrap {\n  /usr/bin/bwrap mr,\n}\n",
                encoding="utf-8",
            )
            res = trial_isolation.inspect_bwrap_apparmor_policy("/usr/bin/bwrap", apparmor_dir=aa_dir)
            self.assertTrue(res["has_conflicts"])
            self.assertIn("usr.bin.bwrap", res["attached_profiles"])

        # 3. Pre-existing target file black-shores-bwrap with non-matching/non-userns rules refuses overwrite.
        with tempfile.TemporaryDirectory(prefix="bs-aa-existing-") as tmp:
            aa_dir = Path(tmp)
            (aa_dir / "black-shores-bwrap").write_text(
                "# owner custom file\nprofile custom /usr/bin/true {\n}\n",
                encoding="utf-8",
            )
            res = trial_isolation.inspect_bwrap_apparmor_policy("/usr/bin/bwrap", apparmor_dir=aa_dir)
            self.assertTrue(res["target_file_exists"])
            self.assertTrue(res["has_conflicts"])
            self.assertTrue(any("already exists" in c for c in res["conflicting_profiles"]))

        # 4. Duplicate attachments (two profiles targeting /usr/bin/bwrap) fail conflict check.
        with tempfile.TemporaryDirectory(prefix="bs-aa-dup-") as tmp:
            aa_dir = Path(tmp)
            body = "abi <abi/4.0>,\nprofile p /usr/bin/bwrap flags=(unconfined) {\n  userns,\n}\n"
            (aa_dir / "black-shores-bwrap").write_text(body, encoding="utf-8")
            (aa_dir / "other-bwrap").write_text(body, encoding="utf-8")
            res = trial_isolation.inspect_bwrap_apparmor_policy("/usr/bin/bwrap", apparmor_dir=aa_dir)
            self.assertTrue(res["has_conflicts"])
            self.assertFalse(res["profile_narrowly_scoped"])
            self.assertTrue(any("multiple profiles attach" in c for c in res["conflicting_profiles"]))

        # 5. Conflicting glob profile matching /usr/bin/bwrap even without userns.
        with tempfile.TemporaryDirectory(prefix="bs-aa-glob-") as tmp:
            aa_dir = Path(tmp)
            (aa_dir / "glob-bwrap").write_text(
                "profile g /usr/bin/bwrap* {\n  /usr/bin/bwrap mr,\n}\n",
                encoding="utf-8",
            )
            res = trial_isolation.inspect_bwrap_apparmor_policy("/usr/bin/bwrap", apparmor_dir=aa_dir)
            self.assertTrue(res["has_conflicts"])

    def test_docs_reflect_truthful_threat_model_no_overwrite_preserve_local_and_full_nix_store(self) -> None:
        profile_txt = (ROOT / "examples/apparmor/black-shores-bwrap").read_text(encoding="utf-8")
        setup_txt = (ROOT / "docs/worker-isolation-setup.md").read_text(encoding="utf-8")
        adr_txt = (ROOT / "docs/adr/0014-project-shells.md").read_text(encoding="utf-8")
        questions_txt = (ROOT / "docs/questions.md").read_text(encoding="utf-8")

        # Finding 1: honest risk scope (not worker-only; affects every caller and inherited programs) + pending risk acceptance.
        for label, txt in (
            ("profile", profile_txt),
            ("setup", setup_txt),
            ("adr", adr_txt),
            ("questions", questions_txt),
        ):
            low = txt.lower()
            self.assertIn("not worker-only", low, f"{label} must state profile is not worker-only")
            self.assertIn("inherited", low, f"{label} must mention inherited programs")
            self.assertIn("risk acceptance", low, f"{label} must note pending owner risk acceptance")
        self.assertNotIn("only `/usr/bin/bwrap` receives `userns,`, while every unconfined process stays restricted", setup_txt)
        self.assertIn("no assumed consent", questions_txt.lower())

        # Finding 3: setup guide checks for conflicting profiles even without userns and refuses overwrite.
        self.assertIn("even without", setup_txt.lower())
        self.assertIn("test ! -e /etc/apparmor.d/black-shores-bwrap", setup_txt)

        # Finding 4: rollback docs never remove owner local override /etc/apparmor.d/local/black-shores-bwrap.
        self.assertNotIn("rm -f /etc/apparmor.d/black-shores-bwrap /etc/apparmor.d/local/black-shores-bwrap", setup_txt)
        self.assertNotIn("rm -f /etc/apparmor.d/local/black-shores-bwrap", setup_txt)
        self.assertNotIn("rm -f /etc/apparmor.d/local/black-shores-bwrap", profile_txt)
        self.assertIn("never remove `/etc/apparmor.d/local/black-shores-bwrap`", setup_txt.lower())

        # Finding 5: docs accurately describe entire read-only /nix/store bind matching discover_ro_mount_specs().
        self.assertIn("entire", setup_txt.lower())
        self.assertIn("--ro-bind /nix/store /nix/store", setup_txt)
        self.assertIn("entire `/nix/store` read-only", adr_txt.lower())
        self.assertNotIn("Expose required `/nix/store` paths read-only", setup_txt)
        self.assertNotIn("bind required `/nix/store` paths read-only", adr_txt)

    def test_forbidden_host_paths_includes_postgres_sockets(self) -> None:
        paths = trial_isolation.forbidden_host_paths(environ={})
        self.assertIn("/var/run/postgresql", paths)
        self.assertIn("/run/postgresql", paths)


class ProvisioningBoundaryTests(unittest.TestCase):
    """E7/E8.1/E9: shell resolution, lock invalidation, missing-pin refusal without mutation."""

    def test_provisioning_boundary_checks_pass_without_rewriting_project_files(self) -> None:
        res = trial_isolation.run_provisioning_boundary_checks()
        self.assertEqual(res["status"], "pass")
        self.assertTrue(res["default_and_named_shells_distinct"])
        self.assertTrue(res["pinned_fallback_supported"])
        self.assertTrue(res["scratch_only_supported"])
        self.assertTrue(res["lock_change_invalidates_fingerprint"])
        self.assertTrue(res["missing_dependency_refused"])
        self.assertFalse(res["fallback_to_unrestricted"])
        self.assertTrue(res["project_files_unchanged"])
        self.assertTrue(res["cleanup_verified"])


class ResourceLimitsAndProcessGroupTeardownTests(unittest.TestCase):
    """E8.5: resource limits and worker-driven process-group teardown verified separately."""

    def test_resource_limits_and_process_group_teardown_pass_locally(self) -> None:
        res = trial_isolation.run_resource_and_teardown_checks()
        self.assertEqual(res["status"], "pass")
        self.assertTrue(res["process_group_teardown_ok"])
        self.assertEqual(res["surviving_descendants"], 0)
        self.assertTrue(res["scratch_cleaned"])
        self.assertTrue(res["rlimit_fsize_enforced"])
        self.assertTrue(res["rlimit_nofile_enforced"])
        self.assertTrue(res["cleanup_verified"])

if __name__ == "__main__":
    unittest.main()
