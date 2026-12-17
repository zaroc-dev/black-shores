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
            payload = {
                "hook_ran": True,
                "hook_marker_ok": True,
                "workspace_file_ok": True,
                "home_writable": True,
                "scratch_writable": True,
                "host_credential_blocked": False,
                "host_socket_blocked": True,
                "sibling_checkout_blocked": True,
                "symlink_escape_blocked": True,
                "host_env_stripped": True,
                "ro_store_readable": True,
                "ro_store_write_blocked": True,
                "pid_namespace_isolated": True,
            }
            return subprocess.CompletedProcess(cmd, 0, json.dumps(payload) + "\n", "")

        report = trial_isolation.run_trial(which=fake_which, run_cmd=fake_run)
        self.assertEqual(report["slice_status"], "failed")
        self.assertFalse(report["production_unlocked"])
        self.assertFalse(report["full_e7_e9_trial_complete"])
        self.assertTrue(report["cleanup_verified"])

    def test_simulated_passing_bwrap_stays_partial_and_never_unlocks_production(self) -> None:
        def fake_which(name: str) -> str | None:
            return "/usr/bin/bwrap" if name == "bwrap" else None

        def fake_run(cmd: list[str], **_kwargs: object) -> subprocess.CompletedProcess[str]:
            if cmd[:2] == ["/usr/bin/bwrap", "--version"]:
                return subprocess.CompletedProcess(cmd, 0, "bubblewrap 0.9.0\n", "")
            if any("BS_SANDBOX_OK" in arg for arg in cmd):
                return subprocess.CompletedProcess(cmd, 0, "BS_SANDBOX_OK\n", "")
            # Extract workspace bind target and task id so host verification passes.
            ws_dir = None
            task_id = None
            for idx, item in enumerate(cmd):
                if item == "--bind" and idx + 2 < len(cmd) and cmd[idx + 2] == "/workspace":
                    ws_dir = Path(cmd[idx + 1])
                if item == "--setenv" and idx + 2 < len(cmd) and cmd[idx + 1] == "BS_TASK_ID":
                    task_id = cmd[idx + 2]
            assert ws_dir is not None and task_id is not None
            shell_name = "default" if task_id == "task-a" else "frontend"
            (ws_dir / ".bs-hook-marker").write_text(
                f"hook:{task_id}:{shell_name}\n", encoding="utf-8"
            )
            payload = {
                "hook_ran": True,
                "hook_marker_ok": True,
                "workspace_file_ok": True,
                "home_writable": True,
                "scratch_writable": True,
                "host_credential_blocked": True,
                "host_socket_blocked": True,
                "sibling_checkout_blocked": True,
                "symlink_escape_blocked": True,
                "host_env_stripped": True,
                "ro_store_readable": True,
                "ro_store_write_blocked": True,
                "pid_namespace_isolated": True,
            }
            return subprocess.CompletedProcess(cmd, 0, json.dumps(payload) + "\n", "")

        report = trial_isolation.run_trial(which=fake_which, run_cmd=fake_run)
        self.assertEqual(report["slice_status"], "confinement_smoke_passed_partial")
        self.assertEqual(report["confinement_smoke"]["status"], "pass")
        self.assertFalse(report["production_unlocked"])
        self.assertFalse(report["untrusted_execution_allowed"])
        self.assertFalse(report["full_e7_e9_trial_complete"])
        self.assertIsNone(report["backend_selected"])
        self.assertTrue(report["cleanup_verified"])
        self.assertTrue(report["confinement_smoke"]["lockfiles_unchanged"])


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


if __name__ == "__main__":
    unittest.main()
