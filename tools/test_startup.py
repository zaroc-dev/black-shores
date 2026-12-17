#!/usr/bin/env python3
"""Isolated startup, Vite proxy BS_ADDR, and graceful shutdown regression tests.

Never touches the repository's .local database and requires no external network or provider.
"""

from __future__ import annotations

import contextlib
import http.server
import json
import os
import re
import shutil
import signal
import socket
import subprocess
import tempfile
import threading
import time
import unittest
from collections.abc import Iterator
from unittest import mock
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
WEB_DIR = ROOT / "apps" / "web"
DEV_SCRIPT = ROOT / "tools" / "dev"
SERVER_BIN = ROOT / "target" / "debug" / "black-shores"

OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def free_port(host: str = "127.0.0.1") -> int:
    family = socket.AF_INET6 if ":" in host else socket.AF_INET
    with socket.socket(family, socket.SOCK_STREAM) as sock:
        sock.bind((host, 0))
        return sock.getsockname()[1]


def tcp_open(host: str, port: int, timeout: float = 0.2) -> bool:
    try:
        with socket.create_connection((host, port), timeout=timeout):
            return True
    except OSError:
        return False


def wait_tcp_closed(host: str, port: int, timeout: float = 5.0) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if not tcp_open(host, port, timeout=0.15):
            return True
        time.sleep(0.1)
    return not tcp_open(host, port, timeout=0.15)


def http_request(
    url: str,
    *,
    method: str = "GET",
    body: dict | None = None,
    timeout: float = 10.0,
) -> tuple[int, str]:
    data = None
    headers = {}
    if body is not None:
        data = json.dumps(body).encode("utf-8")
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with OPENER.open(req, timeout=timeout) as resp:
            return resp.status, resp.read().decode("utf-8")
    except urllib.error.HTTPError as err:
        try:
            return err.code, err.read().decode("utf-8")
        finally:
            err.close()


def wait_for_ready(url: str, proc: subprocess.Popen[str], timeout: float = 20.0) -> None:
    deadline = time.monotonic() + timeout
    last_err: str | None = None
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            out, err = proc.communicate(timeout=2)
            raise AssertionError(
                f"Process exited early (code={proc.returncode}) while waiting for {url}.\n"
                f"stdout:\n{out}\nstderr:\n{err}"
            )
        try:
            status, body = http_request(url, timeout=1.0)
            if status == 200 and body == "ready":
                return
            last_err = f"HTTP {status}: {body!r}"
        except OSError as exc:
            last_err = str(exc)
        time.sleep(0.15)
    raise AssertionError(f"Timed out waiting for {url} (last error: {last_err})")


def load_vite_proxy(bs_addr: str | None) -> subprocess.CompletedProcess[str]:
    env = os.environ.copy()
    if bs_addr is None:
        env.pop("BS_ADDR", None)
    else:
        env["BS_ADDR"] = bs_addr
    script = (
        "import { loadConfigFromFile } from 'vite';"
        "const loaded = await loadConfigFromFile("
        "{ command: 'serve', mode: 'development' }, './vite.config.ts');"
        "console.log(JSON.stringify(loaded?.config?.server?.proxy ?? null));"
    )
    return subprocess.run(
        ["node", "--input-type=module", "-e", script],
        cwd=WEB_DIR,
        env=env,
        capture_output=True,
        text=True,
        timeout=20,
    )


def isolated_env(state_dir: Path, **extra: str) -> dict[str, str]:
    env = os.environ.copy()
    env.update(
        {
            "BS_STATE_DIR": str(state_dir),
            "BS_FIXTURES": "demo",
            "BS_AUTH_MODE": "local_test_stub",
            "HTTP_PROXY": "http://127.0.0.1:1",
            "HTTPS_PROXY": "http://127.0.0.1:1",
            "ALL_PROXY": "http://127.0.0.1:1",
            "NO_PROXY": "127.0.0.1,localhost,::1",
        }
    )
    env.pop("BS_ADDR", None)
    env.pop("BS_SOCKET", None)
    env.pop("PGDATA", None)
    env.pop("BS_WEB_PORT", None)
    env.pop("BS_WEB_DIR", None)
    env.update(extra)
    return env


def ensure_server_built() -> None:
    res = subprocess.run(
        ["cargo", "build", "--locked"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        timeout=180,
    )
    if res.returncode != 0:
        raise AssertionError(f"cargo build failed:\n{res.stdout}\n{res.stderr}")


def stop_pg_if_running(pgdata: Path) -> None:
    if not pgdata.exists():
        return
    env = os.environ.copy()
    env["PGDATA"] = str(pgdata)
    status = subprocess.run(
        ["pg_ctl", "status"], env=env, capture_output=True, text=True, timeout=10
    )
    if status.returncode == 0:
        subprocess.run(
            ["pg_ctl", "-m", "fast", "-w", "stop"],
            env=env,
            capture_output=True,
            text=True,
            timeout=15,
        )


def pg_is_running(pgdata: Path) -> bool:
    env = os.environ.copy()
    env["PGDATA"] = str(pgdata)
    status = subprocess.run(
        ["pg_ctl", "status"], env=env, capture_output=True, text=True, timeout=10
    )
    return status.returncode == 0


def _read_proc_table() -> dict[int, tuple[str, int, int, int]]:
    """Return {pid: (state, ppid, pgrp, starttime)} from Linux /proc."""
    table: dict[int, tuple[str, int, int, int]] = {}
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        pid = int(entry.name)
        try:
            raw = (entry / "stat").read_text(encoding="utf-8", errors="replace")
        except OSError:
            continue
        rparen = raw.rfind(")")
        if rparen == -1:
            continue
        fields = raw[rparen + 2 :].split()
        if len(fields) <= 19:
            continue
        try:
            state = fields[0]
            ppid = int(fields[1])
            pgrp = int(fields[2])
            starttime = int(fields[19])
        except ValueError:
            continue
        table[pid] = (state, ppid, pgrp, starttime)
    return table


def _expand_owned_descendants(
    owned_pids: dict[int, int],
    owned_pgids: set[int],
    root_starttime: int | None,
    root_pid: int | None = None,
) -> None:
    """Merge live descendants of root_pid and already-owned PIDs plus distinct owned child PGIDs."""
    table = _read_proc_table()
    my_pgid = os.getpgrp()
    root_entry = table.get(root_pid) if root_pid is not None else None
    root_pgid = root_entry[2] if root_entry is not None else my_pgid

    children: dict[int, list[int]] = {}
    for pid, (_, ppid, _, _) in table.items():
        children.setdefault(ppid, []).append(pid)

    seeds: list[int] = []
    if root_pid is not None and root_pid in table:
        if root_starttime is None or table[root_pid][3] == root_starttime:
            seeds.append(root_pid)
    for pid, start in list(owned_pids.items()):
        entry = table.get(pid)
        if entry is not None and entry[3] == start:
            seeds.append(pid)

    queue: list[int] = []
    for seed in seeds:
        queue.extend(children.get(seed, ()))

    while queue:
        pid = queue.pop()
        if pid == root_pid or pid in owned_pids:
            continue
        entry = table.get(pid)
        if entry is None:
            continue
        if root_starttime is not None and entry[3] < root_starttime:
            continue
        owned_pids[pid] = entry[3]
        queue.extend(children.get(pid, ()))

    for pid in owned_pids:
        entry = table.get(pid)
        if entry is None:
            continue
        pgid = entry[2]
        if pgid != my_pgid and pgid != root_pgid:
            if pgid in owned_pids or (
                root_starttime is not None
                and all(
                    p in owned_pids
                    for p, (st, _, g, _) in table.items()
                    if g == pgid and st != "Z"
                )
            ):
                owned_pgids.add(pgid)


def snapshot_owned_descendants(
    root_pid: int,
) -> tuple[int | None, dict[int, int], set[int]]:
    """Return (root_starttime, {descendant_pid: starttime}, owned_child_pgids)."""
    table = _read_proc_table()
    root_entry = table.get(root_pid)
    root_starttime = root_entry[3] if root_entry is not None else None
    descendants: dict[int, int] = {}
    owned_pgids: set[int] = set()
    _expand_owned_descendants(descendants, owned_pgids, root_starttime, root_pid=root_pid)
    return root_starttime, descendants, owned_pgids


def alive_owned_processes(
    owned_pids: dict[int, int],
    owned_pgids: set[int],
    root_starttime: int | None,
) -> set[int]:
    """Return live (non-zombie) PIDs matching recorded owned descendants or owned child PGIDs."""
    table = _read_proc_table()
    my_pgid = os.getpgrp()
    alive: set[int] = set()
    for pid, start in owned_pids.items():
        entry = table.get(pid)
        if entry is not None and entry[0] != "Z" and entry[3] == start:
            alive.add(pid)
    for pid, (state, _, pgrp, start) in table.items():
        if state == "Z" or pgrp == my_pgid or pgrp not in owned_pgids:
            continue
        if root_starttime is None or start >= root_starttime:
            alive.add(pid)
    return alive


def pid_is_alive(pid: int, starttime: int | None = None) -> bool:
    """Return True if pid exists, is non-zombie, and matches starttime when provided."""
    entry = _read_proc_table().get(pid)
    if entry is None or entry[0] == "Z":
        return False
    return starttime is None or entry[3] == starttime


class OwnedProcessTracker:
    """Tracks a live Popen handle plus optional recorded descendants."""

    def __init__(self, proc: subprocess.Popen[str]) -> None:
        self.proc = proc
        self.root_start: int | None = None
        self.owned_pids: dict[int, int] = {}
        self.owned_pgids: set[int] = set()

    def record_descendants(self) -> tuple[int | None, dict[int, int], set[int]]:
        root_start, pids, pgids = snapshot_owned_descendants(self.proc.pid)
        if self.root_start is None:
            self.root_start = root_start
        self.owned_pids.update(pids)
        self.owned_pgids.update(pgids)
        return self.root_start, dict(self.owned_pids), set(self.owned_pgids)


@contextlib.contextmanager
def managed_dev_process(
    cmd: list[str],
    *,
    cwd: Path,
    env: dict[str, str] | None = None,
    graceful_timeout: float = 7.0,
    escalation_timeout: float = 5.0,
) -> Iterator[OwnedProcessTracker]:
    """Launch a subprocess and unconditionally run ownership-aware cleanup on exit/failure."""
    proc = subprocess.Popen(
        cmd,
        cwd=cwd,
        env=env,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
    )
    tracker = OwnedProcessTracker(proc)
    try:
        yield tracker
    finally:
        cleanup_dev_process(
            tracker.proc,
            graceful_timeout=graceful_timeout,
            escalation_timeout=escalation_timeout,
            recorded_root_start=tracker.root_start,
            recorded_pids=tracker.owned_pids,
            recorded_pgids=tracker.owned_pgids,
        )


def run_owned_command(
    cmd: list[str],
    *,
    cwd: Path,
    env: dict[str, str] | None = None,
    timeout: float = 20.0,
    graceful_timeout: float = 7.0,
    escalation_timeout: float = 5.0,
) -> subprocess.CompletedProcess[str]:
    """Run cmd via managed_dev_process so timeouts never bypass EXIT/descendant cleanup."""
    with managed_dev_process(
        cmd,
        cwd=cwd,
        env=env,
        graceful_timeout=graceful_timeout,
        escalation_timeout=escalation_timeout,
    ) as tracker:
        stdout, stderr = tracker.proc.communicate(timeout=timeout)
        return subprocess.CompletedProcess(cmd, tracker.proc.returncode, stdout, stderr)


def _signal_owned_processes(
    owned_pids: dict[int, int],
    owned_pgids: set[int],
    root_starttime: int | None,
    sig: signal.Signals,
) -> None:
    """Send sig only to verified owned descendants and verified owned child process groups."""
    table = _read_proc_table()
    my_pgid = os.getpgrp()

    for pgid in sorted(owned_pgids):
        if pgid == my_pgid:
            continue
        members = [
            (pid, start)
            for pid, (state, _, pgrp, start) in table.items()
            if pgrp == pgid and state != "Z"
        ]
        if not members:
            continue
        if root_starttime is None or all(start >= root_starttime for _, start in members):
            try:
                os.killpg(pgid, sig)
            except ProcessLookupError:
                pass
        else:
            for pid, start in members:
                if start >= root_starttime:
                    try:
                        os.kill(pid, sig)
                    except ProcessLookupError:
                        pass

    for pid, start in owned_pids.items():
        entry = table.get(pid)
        if entry is not None and entry[0] != "Z" and entry[3] == start:
            try:
                os.kill(pid, sig)
            except ProcessLookupError:
                pass


def _wait_owned_gone(
    owned_pids: dict[int, int],
    owned_pgids: set[int],
    root_starttime: int | None,
    timeout: float,
) -> set[int]:
    deadline = time.monotonic() + max(0.0, timeout)
    remaining = alive_owned_processes(owned_pids, owned_pgids, root_starttime)
    while remaining and time.monotonic() < deadline:
        time.sleep(0.05)
        remaining = alive_owned_processes(owned_pids, owned_pgids, root_starttime)
    return remaining


def cleanup_dev_process(
    proc: subprocess.Popen[str] | None,
    *,
    graceful_timeout: float = 7.0,
    escalation_timeout: float = 5.0,
    recorded_root_start: int | None = None,
    recorded_pids: dict[int, int] | None = None,
    recorded_pgids: set[int] | None = None,
) -> None:
    """Gracefully SIGTERM supervisor, escalating only to recorded owned descendants/PGIDs."""
    owned_pids: dict[int, int] = dict(recorded_pids) if recorded_pids else {}
    owned_pgids: set[int] = set(recorded_pgids) if recorded_pgids else set()
    root_start: int | None = recorded_root_start

    def _clean_surviving_owned(root_pid: int | None) -> None:
        _expand_owned_descendants(owned_pids, owned_pgids, root_start, root_pid=root_pid)
        if not alive_owned_processes(owned_pids, owned_pgids, root_start):
            return
        _signal_owned_processes(owned_pids, owned_pgids, root_start, signal.SIGTERM)
        term_wait = min(1.5, max(0.2, escalation_timeout / 2.0))
        if _wait_owned_gone(owned_pids, owned_pgids, root_start, term_wait):
            _expand_owned_descendants(owned_pids, owned_pgids, root_start, root_pid=root_pid)
            _signal_owned_processes(owned_pids, owned_pgids, root_start, signal.SIGKILL)
            _wait_owned_gone(owned_pids, owned_pgids, root_start, escalation_timeout)

    if proc is None:
        if owned_pids or owned_pgids:
            _clean_surviving_owned(None)
        return

    try:
        snap_root_start, snap_pids, snap_pgids = snapshot_owned_descendants(proc.pid)
        if root_start is None:
            root_start = snap_root_start
        owned_pids.update(snap_pids)
        owned_pgids.update(snap_pgids)

        if proc.poll() is None:
            try:
                proc.send_signal(signal.SIGTERM)
            except ProcessLookupError:
                pass
            if graceful_timeout > 0:
                try:
                    proc.wait(timeout=graceful_timeout)
                except subprocess.TimeoutExpired:
                    pass

        if proc.poll() is None or alive_owned_processes(owned_pids, owned_pgids, root_start):
            new_root_start, new_pids, new_pgids = snapshot_owned_descendants(proc.pid)
            if root_start is None:
                root_start = new_root_start
            owned_pids.update(new_pids)
            owned_pgids.update(new_pgids)

            if proc.poll() is None:
                try:
                    proc.kill()
                except ProcessLookupError:
                    pass
                try:
                    proc.wait(timeout=max(1.0, escalation_timeout))
                except subprocess.TimeoutExpired:
                    pass

            _clean_surviving_owned(proc.pid)
    finally:
        if proc.stdout is not None:
            proc.stdout.close()
        if proc.stderr is not None:
            proc.stderr.close()


def assert_dev_supports_state_dir() -> None:
    """Safety guard: never invoke tools/dev if it would ignore BS_STATE_DIR and touch .local."""
    if "BS_STATE_DIR" not in DEV_SCRIPT.read_text():
        raise AssertionError(
            "tools/dev does not support BS_STATE_DIR yet; refusing to run against repo .local"
        )


def snapshot_tree(path: Path) -> dict[str, tuple[int, int]]:
    """Return {relpath: (mtime_ns, size)} for files under path, or {} if absent."""
    if not path.exists():
        return {}
    snap: dict[str, tuple[int, int]] = {}
    for root, dirs, files in os.walk(path):
        dirs.sort()
        for name in sorted(files):
            full = Path(root) / name
            try:
                st = full.lstat()
            except FileNotFoundError:
                continue
            snap[str(full.relative_to(path))] = (st.st_mtime_ns, st.st_size)
    return snap


def verify_browser_home(url: str, timeout_ms: int = 30000) -> None:
    """Load Home in a fresh headless Chromium context and verify full module hydration."""
    env = os.environ.copy()
    if not env.get("CHROME_BIN"):
        chrome = shutil.which("google-chrome")
        if chrome:
            env["CHROME_BIN"] = chrome
    env["BS_TEST_URL"] = url
    env["BS_TEST_TIMEOUT_MS"] = str(timeout_ms)
    script = """
import { chromium } from '@playwright/test';

const url = process.env.BS_TEST_URL;
const timeout = Number(process.env.BS_TEST_TIMEOUT_MS || '30000');
const executablePath = process.env.CHROME_BIN || undefined;

const browser = await chromium.launch({ headless: true, executablePath });
const pageErrors = [];
const failedResponses = [];
const failedRequests = [];

try {
  const context = await browser.newContext();
  const page = await context.newPage();
  page.on('pageerror', (err) => pageErrors.push(String(err)));
  page.on('response', (res) => {
    if (res.status() >= 400) {
      failedResponses.push(`${res.status()} ${res.statusText()} ${res.url()}`);
    }
  });
  page.on('requestfailed', (req) => {
    failedRequests.push(`${req.url()} (${req.failure()?.errorText ?? 'failed'})`);
  });

  await page.goto(url, { waitUntil: 'domcontentloaded', timeout });
  await page.getByRole('heading', { name: /^Good (morning|afternoon|evening)/ }).waitFor({ state: 'visible', timeout });
  await page.getByText('Local API · PostgreSQL ready').waitFor({ state: 'visible', timeout });
  await page.waitForLoadState('networkidle', { timeout }).catch(() => {});

  if (pageErrors.length || failedResponses.length || failedRequests.length) {
    console.error(JSON.stringify({ pageErrors, failedResponses, failedRequests }, null, 2));
    process.exit(1);
  }
} catch (err) {
  console.error(String(err));
  console.error(JSON.stringify({ pageErrors, failedResponses, failedRequests }, null, 2));
  process.exit(1);
} finally {
  await browser.close();
}
"""
    res = subprocess.run(
        ["node", "--input-type=module", "-e", script],
        cwd=WEB_DIR,
        env=env,
        capture_output=True,
        text=True,
        timeout=max(45, timeout_ms // 1000 + 20),
    )
    if res.returncode != 0:
        raise AssertionError(
            f"Real browser load/hydration failed for {url}:\nstdout:\n{res.stdout}\nstderr:\n{res.stderr}"
        )


class DummyReadyHandler(http.server.BaseHTTPRequestHandler):
    def do_GET(self) -> None:  # noqa: N802
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.end_headers()
        self.wfile.write(b"ready")

    def log_message(self, format: str, *args: object) -> None:  # noqa: A002
        pass


class StartupIntegrationTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        ensure_server_built()

    def test_vite_proxy_honors_bs_addr_and_enforces_loopback(self) -> None:
        valid_cases = [
            (None, "http://127.0.0.1:3210"),
            ("127.0.0.1:4321", "http://127.0.0.1:4321"),
            ("127.0.0.2:4322", "http://127.0.0.2:4322"),
            ("[::1]:4323", "http://[::1]:4323"),
        ]
        for bs_addr, expected in valid_cases:
            with self.subTest(valid_bs_addr=bs_addr):
                res = load_vite_proxy(bs_addr)
                self.assertEqual(res.returncode, 0, f"stderr:\n{res.stderr}")
                proxy = json.loads(res.stdout.strip().splitlines()[-1])
                self.assertEqual(proxy.get("/api"), expected)

        invalid_cases = [
            "",
            "0.0.0.0:3210",
            "192.168.1.5:3210",
            "[::]:3210",
            "[::ffff:127.0.0.1]:3210",
            "example.com:3210",
            "localhost:3210",
            "http://127.0.0.1:3210",
            "127.0.0.1:0",
            "127.0.0.1:70000",
            "127.0.0.1:3210/api",
            "127.00.0.1:3210",
        ]
        for bs_addr in invalid_cases:
            with self.subTest(invalid_bs_addr=bs_addr):
                res = load_vite_proxy(bs_addr)
                self.assertNotEqual(
                    res.returncode,
                    0,
                    f"Expected Vite config to reject BS_ADDR={bs_addr!r}, got stdout={res.stdout!r}",
                )

    def test_server_graceful_shutdown_on_sigterm(self) -> None:
        with tempfile.TemporaryDirectory(prefix="bs-st-") as tmp:
            base = Path(tmp)
            pgdata = base / "data"
            sockdir = base / "sock"
            sockdir.mkdir(mode=0o700)
            subprocess.run(
                [
                    "initdb",
                    "-U",
                    "shores",
                    "-A",
                    "trust",
                    "--locale=C",
                    "--encoding=UTF8",
                    "-D",
                    str(pgdata),
                ],
                check=True,
                capture_output=True,
            )
            subprocess.run(
                [
                    "pg_ctl",
                    "-D",
                    str(pgdata),
                    "-l",
                    str(base / "postgres.log"),
                    "-o",
                    f"-c listen_addresses='' -p 5432 -k '{sockdir}'",
                    "-w",
                    "start",
                ],
                check=True,
                capture_output=True,
            )
            proc: subprocess.Popen[str] | None = None
            try:
                env = os.environ.copy()
                env["BS_SOCKET"] = str(sockdir)
                env["BS_ADDR"] = "127.0.0.1:0"
                proc = subprocess.Popen(
                    [str(SERVER_BIN)],
                    cwd=ROOT,
                    env=env,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                )
                assert proc.stdout is not None
                line = proc.stdout.readline().strip()
                self.assertIn("Black Shores API on http://", line)
                ready_url = line.split("Black Shores API on ", 1)[1].strip()
                wait_for_ready(ready_url, proc, timeout=10.0)

                proc.send_signal(signal.SIGTERM)
                code = proc.wait(timeout=5.0)
                self.assertEqual(
                    code,
                    0,
                    f"Expected black-shores to exit 0 on SIGTERM (graceful shutdown), got {code}",
                )
            finally:
                cleanup_dev_process(proc)
                stop_pg_if_running(pgdata)

    def test_dev_up_fails_without_starting_ui_when_api_port_busy(self) -> None:
        assert_dev_supports_state_dir()
        busy_port = free_port()
        web_port = free_port()
        dummy = http.server.ThreadingHTTPServer(("127.0.0.1", busy_port), DummyReadyHandler)
        thread = threading.Thread(target=dummy.serve_forever, daemon=True)
        thread.start()

        with tempfile.TemporaryDirectory(prefix="bs-st-") as tmp:
            state_dir = Path(tmp)
            env = isolated_env(
                state_dir,
                BS_ADDR=f"127.0.0.1:{busy_port}",
                BS_WEB_PORT=str(web_port),
            )
            try:
                res = run_owned_command(
                    [str(DEV_SCRIPT), "up"],
                    cwd=ROOT,
                    env=env,
                    timeout=20,
                )
                self.assertNotEqual(
                    res.returncode,
                    0,
                    f"tools/dev up must fail when BS_ADDR port is busy.\nstdout:\n{res.stdout}\nstderr:\n{res.stderr}",
                )
                self.assertFalse(
                    tcp_open("127.0.0.1", web_port),
                    "Vite UI must not start when API bind fails",
                )
                # Ensure the unrelated dummy listener on busy_port was not killed.
                status, body = http_request(f"http://127.0.0.1:{busy_port}/api/ready")
                self.assertEqual((status, body), (200, "ready"))
            finally:
                dummy.shutdown()
                dummy.server_close()
                stop_pg_if_running(state_dir / "postgres")

    def test_dev_up_fails_without_starting_ui_on_non_loopback_bs_addr(self) -> None:
        assert_dev_supports_state_dir()
        web_port = free_port()
        with tempfile.TemporaryDirectory(prefix="bs-st-") as tmp:
            state_dir = Path(tmp)
            env = isolated_env(
                state_dir,
                BS_ADDR=f"0.0.0.0:{free_port()}",
                BS_WEB_PORT=str(web_port),
            )
            try:
                res = run_owned_command(
                    [str(DEV_SCRIPT), "up"],
                    cwd=ROOT,
                    env=env,
                    timeout=20,
                )
                self.assertNotEqual(res.returncode, 0)
                self.assertFalse(
                    tcp_open("127.0.0.1", web_port),
                    "Vite UI must not start when BS_ADDR is non-loopback",
                )
            finally:
                stop_pg_if_running(state_dir / "postgres")

    def test_dev_up_custom_and_ephemeral_bs_addr_proxies_cleans_up_and_preserves_db(self) -> None:
        assert_dev_supports_state_dir()
        local_before = (ROOT / ".local").exists()
        unrelated = subprocess.Popen(["python3", "-c", "import time; time.sleep(60)"])
        self.addCleanup(lambda: (unrelated.terminate(), unrelated.wait(timeout=5)) if unrelated.poll() is None else None)

        with tempfile.TemporaryDirectory(prefix="bs-st-") as tmp:
            state_dir = Path(tmp)
            pgdata = state_dir / "postgres"
            api_port = free_port()
            web_port = free_port()

            proc1: subprocess.Popen[str] | None = None
            proc2: subprocess.Popen[str] | None = None
            try:
                # 1. Start tools/dev up on a custom non-3210 BS_ADDR.
                env1 = isolated_env(
                    state_dir,
                    BS_ADDR=f"127.0.0.1:{api_port}",
                    BS_WEB_PORT=str(web_port),
                )
                proc1 = subprocess.Popen(
                    [str(DEV_SCRIPT), "up"],
                    cwd=ROOT,
                    env=env1,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                )
                wait_for_ready(f"http://127.0.0.1:{web_port}/api/ready", proc1, timeout=25.0)

                status, projects_raw = http_request(f"http://127.0.0.1:{web_port}/api/projects")
                self.assertEqual(status, 200)
                keys = {p["key"] for p in json.loads(projects_raw)["projects"]}
                self.assertEqual(keys, {"WEB", "SHOP"})

                # Persist a new issue through the Vite proxy into PostgreSQL.
                status, created_raw = http_request(
                    f"http://127.0.0.1:{web_port}/api/projects/WEB/issues",
                    method="POST",
                    body={
                        "idempotencyKey": "startup-persist-1",
                        "expectedVersion": 1,
                        "title": "Startup persistence check",
                        "priority": "high",
                    },
                )
                self.assertEqual(status, 200, created_raw)
                created_id = json.loads(created_raw)["issue"]["id"]

                # Stop tools/dev with SIGTERM: API and Vite must stop cleanly, Postgres stays up.
                proc1.send_signal(signal.SIGTERM)
                self.assertEqual(proc1.wait(timeout=10.0), 0)
                self.assertTrue(
                    wait_tcp_closed("127.0.0.1", api_port, timeout=5.0),
                    "API port remained open after SIGTERM to tools/dev",
                )
                self.assertTrue(
                    wait_tcp_closed("127.0.0.1", web_port, timeout=5.0),
                    "Web/Vite port remained open after SIGTERM to tools/dev",
                )
                self.assertIsNone(
                    unrelated.poll(),
                    "Unrelated sibling process must not be killed by tools/dev cleanup",
                )
                self.assertTrue(
                    pg_is_running(pgdata),
                    "PostgreSQL should remain running after stopping tools/dev up",
                )

                # 2. Restart tools/dev up with ephemeral BS_ADDR=127.0.0.1:0 on the same state dir.
                web_port2 = free_port()
                env2 = isolated_env(
                    state_dir,
                    BS_ADDR="127.0.0.1:0",
                    BS_WEB_PORT=str(web_port2),
                )
                proc2 = subprocess.Popen(
                    [str(DEV_SCRIPT), "up"],
                    cwd=ROOT,
                    env=env2,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                )
                wait_for_ready(f"http://127.0.0.1:{web_port2}/api/ready", proc2, timeout=25.0)

                status, issue_raw = http_request(
                    f"http://127.0.0.1:{web_port2}/api/issues/{created_id}"
                )
                self.assertEqual(status, 200, issue_raw)
                self.assertEqual(json.loads(issue_raw)["title"], "Startup persistence check")

                # Stop second run with SIGINT (Ctrl+C).
                proc2.send_signal(signal.SIGINT)
                self.assertEqual(proc2.wait(timeout=10.0), 0)
                self.assertTrue(
                    wait_tcp_closed("127.0.0.1", web_port2, timeout=5.0),
                    "Web/Vite port remained open after SIGINT to tools/dev",
                )
                self.assertTrue(pg_is_running(pgdata))

                # 3. tools/dev stop shuts down the isolated PostgreSQL cleanly.
                stop_res = run_owned_command(
                    [str(DEV_SCRIPT), "stop"],
                    cwd=ROOT,
                    env=isolated_env(state_dir),
                    timeout=15,
                )
                self.assertEqual(stop_res.returncode, 0, stop_res.stderr)
                self.assertFalse(pg_is_running(pgdata))
            finally:
                for p in (proc1, proc2):
                    cleanup_dev_process(p)
                stop_pg_if_running(pgdata)

        self.assertEqual(
            (ROOT / ".local").exists(),
            local_before,
            "Isolated startup tests must not create or touch repo .local",
        )

    def test_surviving_dev_instance_browser_hydrates_after_sibling_dev_and_build(self) -> None:
        assert_dev_supports_state_dir()
        repo_vite_cache = WEB_DIR / "node_modules" / ".vite"
        repo_svelte_kit = WEB_DIR / ".svelte-kit"
        repo_vite_before = snapshot_tree(repo_vite_cache)
        repo_kit_before = snapshot_tree(repo_svelte_kit)

        with (
            tempfile.TemporaryDirectory(prefix="bs-p1-") as tmp_a,
            tempfile.TemporaryDirectory(prefix="bs-p2-") as tmp_b,
            tempfile.TemporaryDirectory(prefix="bs-p3-") as tmp_c,
        ):
            state_a, state_b, state_c = Path(tmp_a), Path(tmp_b), Path(tmp_c)
            port_a, port_b, port_c = free_port(), free_port(), free_port()
            proc_a: subprocess.Popen[str] | None = None
            proc_b: subprocess.Popen[str] | None = None
            proc_c: subprocess.Popen[str] | None = None
            try:
                # 1. Start primary dev instance A and verify real Chromium hydration.
                proc_a = subprocess.Popen(
                    [str(DEV_SCRIPT), "up"],
                    cwd=ROOT,
                    env=isolated_env(state_a, BS_ADDR="127.0.0.1:0", BS_WEB_PORT=str(port_a)),
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                )
                wait_for_ready(f"http://127.0.0.1:{port_a}/api/ready", proc_a, timeout=25.0)
                verify_browser_home(f"http://127.0.0.1:{port_a}/")

                web_a = state_a / "web"
                deps_meta_a = web_a / "node_modules" / ".vite" / "deps" / "_metadata.json"
                self.assertTrue(
                    deps_meta_a.is_file(),
                    f"Primary isolated dev instance did not populate {deps_meta_a}",
                )
                deps_meta_a_before = deps_meta_a.read_bytes()

                # 1b. A duplicate tools/dev up targeting the SAME BS_STATE_DIR must still be
                #     rejected by Vite's real command lock (not bypassed), leaving A intact.
                dup_port = free_port()
                dup_res = run_owned_command(
                    [str(DEV_SCRIPT), "up"],
                    cwd=ROOT,
                    env=isolated_env(state_a, BS_ADDR="127.0.0.1:0", BS_WEB_PORT=str(dup_port)),
                    timeout=25,
                )
                self.assertNotEqual(
                    dup_res.returncode,
                    0,
                    "Duplicate tools/dev up on same BS_STATE_DIR must be rejected by Vite lock",
                )
                self.assertIn("Found another Vite dev process", dup_res.stderr)
                self.assertFalse(tcp_open("127.0.0.1", dup_port))

                # 2. Start sibling dev instance B and terminate it shortly after /api/ready
                #    (reproduces startup test stopping sibling Vite mid-optimization).
                proc_b = subprocess.Popen(
                    [str(DEV_SCRIPT), "up"],
                    cwd=ROOT,
                    env=isolated_env(state_b, BS_ADDR="127.0.0.1:0", BS_WEB_PORT=str(port_b)),
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                )
                wait_for_ready(f"http://127.0.0.1:{port_b}/api/ready", proc_b, timeout=25.0)
                proc_b.send_signal(signal.SIGTERM)
                self.assertEqual(proc_b.wait(timeout=10.0), 0)
                self.assertTrue(wait_tcp_closed("127.0.0.1", port_b, timeout=5.0))

                # 3. Immediately open a fresh Chromium context against surviving primary dev
                #    instance A. If B shared A's Vite cacheDir, B invalidated/deleted deps/
                #    and A returns HTTP 504 Outdated Optimize Dep.
                verify_browser_home(f"http://127.0.0.1:{port_a}/")

                # 4. Start sibling dev instance C, hydrate in Chromium, then stop via SIGINT,
                #    and verify surviving primary A still hydrates in a fresh browser context.
                proc_c = subprocess.Popen(
                    [str(DEV_SCRIPT), "up"],
                    cwd=ROOT,
                    env=isolated_env(state_c, BS_ADDR="127.0.0.1:0", BS_WEB_PORT=str(port_c)),
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                )
                wait_for_ready(f"http://127.0.0.1:{port_c}/api/ready", proc_c, timeout=25.0)
                verify_browser_home(f"http://127.0.0.1:{port_c}/")
                proc_c.send_signal(signal.SIGINT)
                self.assertEqual(proc_c.wait(timeout=10.0), 0)
                self.assertTrue(wait_tcp_closed("127.0.0.1", port_c, timeout=5.0))

                verify_browser_home(f"http://127.0.0.1:{port_a}/")

                # 5. Running svelte-kit sync + vite build in primary A's web workspace while
                #    primary dev instance A is running MUST NOT break A's live browser hydration.
                build_env = os.environ.copy()
                build_env.pop("BS_ADDR", None)
                sync_res = run_owned_command(
                    [str(web_a / "node_modules" / ".bin" / "svelte-kit"), "sync"],
                    cwd=web_a,
                    env=build_env,
                    timeout=60,
                )
                self.assertEqual(
                    sync_res.returncode,
                    0,
                    f"svelte-kit sync in {web_a} failed:\n{sync_res.stdout}\n{sync_res.stderr}",
                )
                build_res = run_owned_command(
                    ["npm", "--prefix", str(web_a), "run", "build"],
                    cwd=ROOT,
                    env=build_env,
                    timeout=60,
                )
                self.assertEqual(
                    build_res.returncode,
                    0,
                    f"npm run build in {web_a} failed:\n{build_res.stdout}\n{build_res.stderr}",
                )
                verify_browser_home(f"http://127.0.0.1:{port_a}/")

                # 6. Primary A's own optimized deps metadata must be untouched, and isolated
                #    tools/dev runs must NOT use --bypass-lock or mutate repo caches.
                self.assertEqual(
                    deps_meta_a.read_bytes(),
                    deps_meta_a_before,
                    "Sibling dev/build altered primary instance's Vite deps/_metadata.json",
                )
                self.assertNotIn(
                    "--bypass-lock",
                    DEV_SCRIPT.read_text(),
                    "tools/dev must isolate cache/state rather than bypassing Vite command locks",
                )
                self.assertEqual(
                    snapshot_tree(repo_vite_cache),
                    repo_vite_before,
                    "Isolated tools/dev runs mutated repo apps/web/node_modules/.vite",
                )
                self.assertEqual(
                    snapshot_tree(repo_svelte_kit),
                    repo_kit_before,
                    "Isolated tools/dev runs mutated repo apps/web/.svelte-kit",
                )
            finally:
                for p in (proc_a, proc_b, proc_c):
                    cleanup_dev_process(p)
                for st in (state_a, state_b, state_c):
                    stop_pg_if_running(st / "postgres")

    def test_isolated_web_reconciles_deleted_and_renamed_sources_and_assets_across_restart(
        self,
    ) -> None:
        assert_dev_supports_state_dir()
        with tempfile.TemporaryDirectory(prefix="bs-snap-") as tmp:
            base = Path(tmp)
            fake_repo = base / "repo"
            state_dir = base / "state"
            pgdata = state_dir / "postgres"

            # Build an isolated copy of tools/dev and apps/web in TMPDIR so repo files are untouched.
            (fake_repo / "tools").mkdir(parents=True)
            fake_dev = fake_repo / "tools" / "dev"
            shutil.copy2(DEV_SCRIPT, fake_dev)

            (fake_repo / "target" / "debug").mkdir(parents=True)
            (fake_repo / "target" / "debug" / "black-shores").symlink_to(SERVER_BIN)

            # Lightweight cargo shim in TMPDIR so tools/dev uses the already-built binary without
            # recompiling or mutating the repo target directory.
            shim_bin = base / "bin"
            shim_bin.mkdir()
            cargo_shim = shim_bin / "cargo"
            cargo_shim.write_text("#!/usr/bin/env bash\nexit 0\n", encoding="utf-8")
            cargo_shim.chmod(0o755)

            fake_web = fake_repo / "apps" / "web"
            fake_web.mkdir(parents=True)
            for name in ("package.json", "tsconfig.json", "vite.config.ts"):
                src_file = WEB_DIR / name
                if src_file.is_file():
                    shutil.copy2(src_file, fake_web / name)
            shutil.copytree(WEB_DIR / "src", fake_web / "src")
            if (WEB_DIR / "static").is_dir():
                shutil.copytree(WEB_DIR / "static", fake_web / "static")
            else:
                (fake_web / "static").mkdir()
            (fake_web / "node_modules").symlink_to(WEB_DIR / "node_modules")

            old_route_dir = fake_web / "src" / "routes" / "stale-route"
            old_route_dir.mkdir(parents=True)
            (old_route_dir / "+page.svelte").write_text(
                "<h1>OLD_ROUTE_MARKER</h1>\n", encoding="utf-8"
            )
            old_asset = fake_web / "static" / "stale-asset.txt"
            old_asset.write_text("OLD_ASSET_MARKER\n", encoding="utf-8")

            proc1: subprocess.Popen[str] | None = None
            proc2: subprocess.Popen[str] | None = None
            try:
                # Run 1: start against state_dir and confirm old route and asset are served.
                port1 = free_port()
                env1 = isolated_env(
                    state_dir,
                    BS_ADDR="127.0.0.1:0",
                    BS_WEB_PORT=str(port1),
                    PATH=f"{shim_bin}:{os.environ.get('PATH', '')}",
                )
                proc1 = subprocess.Popen(
                    [str(fake_dev), "up"],
                    cwd=fake_repo,
                    env=env1,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                )
                wait_for_ready(f"http://127.0.0.1:{port1}/api/ready", proc1, timeout=25.0)

                status, body = http_request(f"http://127.0.0.1:{port1}/stale-route")
                self.assertEqual(status, 200, body)
                self.assertIn("OLD_ROUTE_MARKER", body)

                status, body = http_request(f"http://127.0.0.1:{port1}/stale-asset.txt")
                self.assertEqual(status, 200, body)
                self.assertIn("OLD_ASSET_MARKER", body)

                dst_web = state_dir / "web"
                self.assertTrue((dst_web / "src" / "routes" / "stale-route" / "+page.svelte").is_file())
                self.assertTrue((dst_web / "static" / "stale-asset.txt").is_file())

                # Stop Run 1 cleanly.
                proc1.send_signal(signal.SIGTERM)
                self.assertEqual(proc1.wait(timeout=10.0), 0)
                self.assertTrue(wait_tcp_closed("127.0.0.1", port1, timeout=5.0))

                # Place cache sentinels and unrelated files in destination snapshot to ensure
                # reconciliation does not wipe caches or unmanaged paths.
                vite_cache_dir = dst_web / "node_modules" / ".vite"
                vite_cache_dir.mkdir(parents=True, exist_ok=True)
                vite_cache_sentinel = vite_cache_dir / "cache-sentinel.txt"
                vite_cache_sentinel.write_text("KEEP_VITE_CACHE\n", encoding="utf-8")

                kit_dir = dst_web / ".svelte-kit"
                kit_dir.mkdir(parents=True, exist_ok=True)
                kit_sentinel = kit_dir / "kit-sentinel.txt"
                kit_sentinel.write_text("KEEP_KIT_CACHE\n", encoding="utf-8")

                unrelated_root = dst_web / "unrelated-keep.txt"
                unrelated_root.write_text("KEEP_ROOT_FILE\n", encoding="utf-8")
                unrelated_dir_file = dst_web / "custom-keep" / "note.txt"
                unrelated_dir_file.parent.mkdir(parents=True, exist_ok=True)
                unrelated_dir_file.write_text("KEEP_CUSTOM_DIR\n", encoding="utf-8")
                unmanaged_src_file = dst_web / "src" / "unmanaged-keep.txt"
                unmanaged_src_file.write_text("KEEP_UNMANAGED_SRC\n", encoding="utf-8")
                unmanaged_static_file = dst_web / "static" / "unmanaged-keep.txt"
                unmanaged_static_file.write_text("KEEP_UNMANAGED_STATIC\n", encoding="utf-8")

                # Delete old route & rename to a new route; rename old static asset.
                shutil.rmtree(old_route_dir)
                new_route_dir = fake_web / "src" / "routes" / "renamed-route"
                new_route_dir.mkdir(parents=True)
                (new_route_dir / "+page.svelte").write_text(
                    "<h1>NEW_ROUTE_MARKER</h1>\n", encoding="utf-8"
                )
                old_asset.rename(fake_web / "static" / "renamed-asset.txt")
                (fake_web / "static" / "renamed-asset.txt").write_text(
                    "NEW_ASSET_MARKER\n", encoding="utf-8"
                )

                # Run 2: restart against the SAME state_dir.
                port2 = free_port()
                env2 = isolated_env(
                    state_dir,
                    BS_ADDR="127.0.0.1:0",
                    BS_WEB_PORT=str(port2),
                    PATH=f"{shim_bin}:{os.environ.get('PATH', '')}",
                )
                proc2 = subprocess.Popen(
                    [str(fake_dev), "up"],
                    cwd=fake_repo,
                    env=env2,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                )
                wait_for_ready(f"http://127.0.0.1:{port2}/api/ready", proc2, timeout=25.0)

                # Deleted/renamed managed source & static paths must be absent on disk.
                self.assertFalse(
                    (dst_web / "src" / "routes" / "stale-route" / "+page.svelte").exists(),
                    "Deleted route file remained in reused isolated web snapshot",
                )
                self.assertFalse(
                    (dst_web / "src" / "routes" / "stale-route").exists(),
                    "Empty deleted route directory remained in reused isolated web snapshot",
                )
                self.assertFalse(
                    (dst_web / "static" / "stale-asset.txt").exists(),
                    "Deleted/renamed static asset remained in reused isolated web snapshot",
                )
                self.assertTrue(
                    (dst_web / "src" / "routes" / "renamed-route" / "+page.svelte").is_file()
                )
                self.assertTrue((dst_web / "static" / "renamed-asset.txt").is_file())

                # Generated caches and unrelated/unmanaged files must be preserved.
                self.assertEqual(vite_cache_sentinel.read_text(encoding="utf-8"), "KEEP_VITE_CACHE\n")
                self.assertEqual(kit_sentinel.read_text(encoding="utf-8"), "KEEP_KIT_CACHE\n")
                self.assertEqual(unrelated_root.read_text(encoding="utf-8"), "KEEP_ROOT_FILE\n")
                self.assertEqual(
                    unrelated_dir_file.read_text(encoding="utf-8"), "KEEP_CUSTOM_DIR\n"
                )
                self.assertEqual(
                    unmanaged_src_file.read_text(encoding="utf-8"), "KEEP_UNMANAGED_SRC\n"
                )
                self.assertEqual(
                    unmanaged_static_file.read_text(encoding="utf-8"), "KEEP_UNMANAGED_STATIC\n"
                )

                # Vite must serve 404 for the old route/asset and 200 for the renamed ones.
                status, body = http_request(f"http://127.0.0.1:{port2}/stale-route")
                self.assertEqual(status, 404, f"Expected 404 for deleted route, got {status}: {body[:200]}")

                status, body = http_request(f"http://127.0.0.1:{port2}/stale-asset.txt")
                self.assertEqual(status, 404, f"Expected 404 for deleted static asset, got {status}")

                status, body = http_request(f"http://127.0.0.1:{port2}/renamed-route")
                self.assertEqual(status, 200, body)
                self.assertIn("NEW_ROUTE_MARKER", body)

                status, body = http_request(f"http://127.0.0.1:{port2}/renamed-asset.txt")
                self.assertEqual(status, 200, body)
                self.assertIn("NEW_ASSET_MARKER", body)

                proc2.send_signal(signal.SIGTERM)
                self.assertEqual(proc2.wait(timeout=10.0), 0)
                self.assertTrue(wait_tcp_closed("127.0.0.1", port2, timeout=5.0))
            finally:
                for p in (proc1, proc2):
                    cleanup_dev_process(p)
                stop_pg_if_running(pgdata)

    def test_isolated_env_scrubs_inherited_bs_web_dir_and_leaves_sentinel_untouched(self) -> None:
        assert_dev_supports_state_dir()
        with tempfile.TemporaryDirectory(prefix="bs-webdir-") as tmp:
            base = Path(tmp)
            state_dir = base / "state"
            sentinel_web = base / "sentinel-web"
            explicit_web = base / "explicit-web"
            sentinel_web.mkdir()
            (sentinel_web / "sentinel.txt").write_text("DO_NOT_TOUCH\n", encoding="utf-8")
            sentinel_before = snapshot_tree(sentinel_web)

            proc: subprocess.Popen[str] | None = None
            try:
                with mock.patch.dict(os.environ, {"BS_WEB_DIR": str(sentinel_web)}):
                    env_scrubbed = isolated_env(state_dir)
                    self.assertNotIn(
                        "BS_WEB_DIR",
                        env_scrubbed,
                        "isolated_env must scrub inherited BS_WEB_DIR unless explicitly passed",
                    )
                    env_explicit = isolated_env(state_dir, BS_WEB_DIR=str(explicit_web))
                    self.assertEqual(env_explicit.get("BS_WEB_DIR"), str(explicit_web))

                    web_port = free_port()
                    run_env = isolated_env(
                        state_dir, BS_ADDR="127.0.0.1:0", BS_WEB_PORT=str(web_port)
                    )
                    proc = subprocess.Popen(
                        [str(DEV_SCRIPT), "up"],
                        cwd=ROOT,
                        env=run_env,
                        stdout=subprocess.PIPE,
                        stderr=subprocess.PIPE,
                        text=True,
                    )
                    wait_for_ready(f"http://127.0.0.1:{web_port}/api/ready", proc, timeout=25.0)

                    proc.send_signal(signal.SIGTERM)
                    self.assertEqual(proc.wait(timeout=10.0), 0)
                    self.assertTrue(wait_tcp_closed("127.0.0.1", web_port, timeout=5.0))

                self.assertEqual(
                    snapshot_tree(sentinel_web),
                    sentinel_before,
                    "Inherited BS_WEB_DIR sentinel workspace was modified by isolated run",
                )
                self.assertTrue(
                    (state_dir / "web" / "package.json").is_file(),
                    "Expected isolated run to populate BS_STATE_DIR/web",
                )
            finally:
                cleanup_dev_process(proc)
                stop_pg_if_running(state_dir / "postgres")

    def test_forced_failure_and_timeout_cleanup_stops_owned_descendants_only(self) -> None:
        assert_dev_supports_state_dir()
        unrelated_same_pg, unrelated_own_sess = self._spawn_unrelated_sentinels()

        # 1. Forced failure cleanup on a live tools/dev up (graceful path).
        with tempfile.TemporaryDirectory(prefix="bs-clean-graceful-") as tmp:
            state_dir = Path(tmp)
            pgdata = state_dir / "postgres"
            api_port = free_port()
            web_port = free_port()
            proc: subprocess.Popen[str] | None = None
            root_start: int | None = None
            owned_pids: dict[int, int] = {}
            owned_pgids: set[int] = set()
            try:
                proc = subprocess.Popen(
                    [str(DEV_SCRIPT), "up"],
                    cwd=ROOT,
                    env=isolated_env(
                        state_dir,
                        BS_ADDR=f"127.0.0.1:{api_port}",
                        BS_WEB_PORT=str(web_port),
                    ),
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                )
                wait_for_ready(f"http://127.0.0.1:{web_port}/api/ready", proc, timeout=25.0)
                root_start, owned_pids, owned_pgids = snapshot_owned_descendants(proc.pid)
                self.assertTrue(owned_pids, "Expected live API/Vite descendants under tools/dev")
                self.assertTrue(owned_pgids, "Expected separately-sessioned Vite child PGID")

                cleanup_dev_process(proc)

                self.assertIsNotNone(proc.poll())
                self.assertTrue(
                    wait_tcp_closed("127.0.0.1", api_port, timeout=3.0),
                    "API port remained open after forced failure cleanup",
                )
                self.assertTrue(
                    wait_tcp_closed("127.0.0.1", web_port, timeout=3.0),
                    "Vite port remained open after forced failure cleanup",
                )
                self.assertEqual(
                    alive_owned_processes(owned_pids, owned_pgids, root_start),
                    set(),
                    "Owned descendants remained alive after forced failure cleanup",
                )
                self.assertIsNone(unrelated_same_pg.poll(), "Unrelated same-PGID process was killed")
                self.assertIsNone(
                    unrelated_own_sess.poll(), "Unrelated separate-session process was killed"
                )
                self.assertTrue(
                    pg_is_running(pgdata),
                    "PostgreSQL should remain up until explicit separate stop_pg_if_running",
                )
            finally:
                cleanup_dev_process(
                    proc,
                    recorded_root_start=root_start,
                    recorded_pids=owned_pids,
                    recorded_pgids=owned_pgids,
                )
                stop_pg_if_running(pgdata)

        # 2. Forced timeout escalation on a live tools/dev up (graceful_timeout=0 triggers escalation).
        with tempfile.TemporaryDirectory(prefix="bs-clean-escalate-") as tmp:
            state_dir = Path(tmp)
            pgdata = state_dir / "postgres"
            api_port = free_port()
            web_port = free_port()
            proc = None
            root_start = None
            owned_pids = {}
            owned_pgids = set()
            try:
                proc = subprocess.Popen(
                    [str(DEV_SCRIPT), "up"],
                    cwd=ROOT,
                    env=isolated_env(
                        state_dir,
                        BS_ADDR=f"127.0.0.1:{api_port}",
                        BS_WEB_PORT=str(web_port),
                    ),
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                )
                wait_for_ready(f"http://127.0.0.1:{web_port}/api/ready", proc, timeout=25.0)
                root_start, owned_pids, owned_pgids = snapshot_owned_descendants(proc.pid)
                self.assertTrue(owned_pids)
                self.assertTrue(owned_pgids)

                cleanup_dev_process(proc, graceful_timeout=0.0, escalation_timeout=5.0)

                self.assertIsNotNone(proc.poll())
                self.assertTrue(
                    wait_tcp_closed("127.0.0.1", api_port, timeout=3.0),
                    "API port remained open after escalation cleanup",
                )
                self.assertTrue(
                    wait_tcp_closed("127.0.0.1", web_port, timeout=3.0),
                    "Vite port remained open after escalation cleanup",
                )
                self.assertEqual(
                    alive_owned_processes(owned_pids, owned_pgids, root_start),
                    set(),
                    "Owned descendants remained alive after escalation cleanup",
                )
                self.assertIsNone(unrelated_same_pg.poll(), "Unrelated same-PGID process was killed")
                self.assertIsNone(
                    unrelated_own_sess.poll(), "Unrelated separate-session process was killed"
                )
                self.assertTrue(
                    pg_is_running(pgdata),
                    "PostgreSQL should remain up until explicit separate stop_pg_if_running",
                )
            finally:
                cleanup_dev_process(
                    proc,
                    recorded_root_start=root_start,
                    recorded_pids=owned_pids,
                    recorded_pgids=owned_pgids,
                )
                stop_pg_if_running(pgdata)

        # 3. Deterministic SIGTERM-ignoring supervisor + SIGTERM-ignoring setsid child & grandchild.
        with tempfile.TemporaryDirectory(prefix="bs-clean-stub-") as tmp:
            stub_dir = Path(tmp)
            direct_port = free_port()
            setsid_port = free_port()
            stub_script = stub_dir / "stub_supervisor.py"
            stub_script.write_text(
                "\n".join(
                    [
                        "import os, signal, socket, subprocess, sys, time",
                        "signal.signal(signal.SIGTERM, signal.SIG_IGN)",
                        "direct_port, setsid_port = int(sys.argv[1]), int(sys.argv[2])",
                        "listener_code = (",
                        "    'import signal, socket, sys, time; '",
                        "    'signal.signal(signal.SIGTERM, signal.SIG_IGN); '",
                        "    's = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); '",
                        "    's.bind((\"127.0.0.1\", int(sys.argv[1]))); s.listen(5); '",
                        "    'time.sleep(120)'",
                        ")",
                        "c1 = subprocess.Popen([sys.executable, '-c', listener_code, str(direct_port)])",
                        "setsid_parent_code = (",
                        "    'import signal, subprocess, sys, time; '",
                        "    'signal.signal(signal.SIGTERM, signal.SIG_IGN); '",
                        "    'gc = subprocess.Popen([sys.executable, \"-c\", sys.argv[1], sys.argv[2]]); '",
                        "    'time.sleep(120)'",
                        ")",
                        "c2 = subprocess.Popen(",
                        "    [sys.executable, '-c', setsid_parent_code, listener_code, str(setsid_port)],",
                        "    start_new_session=True,",
                        ")",
                        "time.sleep(120)",
                    ]
                )
                + "\n",
                encoding="utf-8",
            )
            stub_proc: subprocess.Popen[str] | None = None
            root_start = None
            owned_pids = {}
            owned_pgids = set()
            try:
                stub_proc = subprocess.Popen(
                    ["python3", str(stub_script), str(direct_port), str(setsid_port)],
                    cwd=stub_dir,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                    text=True,
                )
                deadline = time.monotonic() + 10.0
                while time.monotonic() < deadline:
                    if tcp_open("127.0.0.1", direct_port) and tcp_open("127.0.0.1", setsid_port):
                        break
                    time.sleep(0.05)
                self.assertTrue(tcp_open("127.0.0.1", direct_port))
                self.assertTrue(tcp_open("127.0.0.1", setsid_port))

                root_start, owned_pids, owned_pgids = snapshot_owned_descendants(stub_proc.pid)
                self.assertGreaterEqual(len(owned_pids), 3)
                self.assertTrue(owned_pgids)

                cleanup_dev_process(stub_proc, graceful_timeout=0.2, escalation_timeout=5.0)

                self.assertIsNotNone(stub_proc.poll())
                self.assertTrue(
                    wait_tcp_closed("127.0.0.1", direct_port, timeout=3.0),
                    "Direct child port remained open after SIGTERM-ignoring escalation",
                )
                self.assertTrue(
                    wait_tcp_closed("127.0.0.1", setsid_port, timeout=3.0),
                    "Setsid grandchild port remained open after SIGTERM-ignoring escalation",
                )
                self.assertEqual(
                    alive_owned_processes(owned_pids, owned_pgids, root_start),
                    set(),
                    "SIGTERM-ignoring descendants remained alive after escalation",
                )
                self.assertIsNone(unrelated_same_pg.poll(), "Unrelated same-PGID process was killed")
                self.assertIsNone(
                    unrelated_own_sess.poll(), "Unrelated separate-session process was killed"
                )
            finally:
                cleanup_dev_process(
                    stub_proc,
                    graceful_timeout=0.2,
                    escalation_timeout=5.0,
                    recorded_root_start=root_start,
                    recorded_pids=owned_pids,
                    recorded_pgids=owned_pgids,
                )

    def _spawn_unrelated_sentinels(
        self,
    ) -> tuple[subprocess.Popen[bytes], subprocess.Popen[bytes]]:
        unrelated_same_pg = subprocess.Popen(["python3", "-c", "import time; time.sleep(120)"])
        unrelated_own_sess = subprocess.Popen(
            ["python3", "-c", "import time; time.sleep(120)"],
            start_new_session=True,
        )
        self.addCleanup(
            lambda: (unrelated_same_pg.terminate(), unrelated_same_pg.wait(timeout=5))
            if unrelated_same_pg.poll() is None
            else None
        )
        self.addCleanup(
            lambda: (unrelated_own_sess.terminate(), unrelated_own_sess.wait(timeout=5))
            if unrelated_own_sess.poll() is None
            else None
        )
        return unrelated_same_pg, unrelated_own_sess

    @staticmethod
    def _safety_reap_observed(
        proc: subprocess.Popen[str] | None,
        root_pid: int | None,
        root_start: int | None,
        owned_pids: dict[int, int],
        owned_pgids: set[int],
    ) -> None:
        """Hygiene fallback so failed test runs never leak observed test processes."""
        if proc is not None and proc.poll() is None:
            cleanup_dev_process(proc, graceful_timeout=1.0, escalation_timeout=3.0)
        if root_pid is not None and pid_is_alive(root_pid, root_start):
            try:
                os.kill(root_pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        for pid in alive_owned_processes(owned_pids, owned_pgids, root_start):
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass

    def test_early_readiness_failure_cleans_up_supervisor_and_descendants_without_records(
        self,
    ) -> None:
        assert_dev_supports_state_dir()
        unrelated_same_pg, unrelated_own_sess = self._spawn_unrelated_sentinels()

        with tempfile.TemporaryDirectory(prefix="bs-early-ready-") as tmp:
            state_dir = Path(tmp)
            pgdata = state_dir / "postgres"
            api_port = free_port()
            web_port = free_port()
            observed_proc: subprocess.Popen[str] | None = None
            obs_root_pid: int | None = None
            obs_root_start: int | None = None
            obs_pids: dict[int, int] = {}
            obs_pgids: set[int] = set()
            try:
                with self.assertRaisesRegex(AssertionError, "Timed out waiting for"):
                    with managed_dev_process(
                        [str(DEV_SCRIPT), "up"],
                        cwd=ROOT,
                        env=isolated_env(
                            state_dir,
                            BS_ADDR=f"127.0.0.1:{api_port}",
                            BS_WEB_PORT=str(web_port),
                        ),
                    ) as tracker:
                        observed_proc = tracker.proc
                        wait_for_ready(
                            f"http://127.0.0.1:{web_port}/api/ready", tracker.proc, timeout=25.0
                        )
                        # Observe externally for assertions WITHOUT populating tracker records.
                        obs_root_pid = tracker.proc.pid
                        obs_root_start, obs_pids, obs_pgids = snapshot_owned_descendants(
                            tracker.proc.pid
                        )
                        self.assertEqual(tracker.owned_pids, {})
                        self.assertEqual(tracker.owned_pgids, set())
                        self.assertTrue(obs_pids)
                        self.assertTrue(obs_pgids)
                        # Simulate readiness failure before any ownership record exists.
                        wait_for_ready(
                            f"http://127.0.0.1:{free_port()}/api/ready", tracker.proc, timeout=0.3
                        )

                assert obs_root_pid is not None
                self.assertFalse(
                    pid_is_alive(obs_root_pid, obs_root_start),
                    "Supervisor remained alive after early readiness failure",
                )
                self.assertTrue(
                    wait_tcp_closed("127.0.0.1", api_port, timeout=3.0),
                    "API port remained open after early readiness failure",
                )
                self.assertTrue(
                    wait_tcp_closed("127.0.0.1", web_port, timeout=3.0),
                    "Vite port remained open after early readiness failure",
                )
                self.assertEqual(
                    alive_owned_processes(obs_pids, obs_pgids, obs_root_start),
                    set(),
                    "Owned API/Vite descendants remained alive after early readiness failure",
                )
                self.assertIsNone(unrelated_same_pg.poll(), "Unrelated same-PGID sentinel killed")
                self.assertIsNone(
                    unrelated_own_sess.poll(), "Unrelated separate-session sentinel killed"
                )
                self.assertTrue(
                    pg_is_running(pgdata),
                    "PostgreSQL should remain up until explicit separate stop_pg_if_running",
                )
            finally:
                self._safety_reap_observed(
                    observed_proc, obs_root_pid, obs_root_start, obs_pids, obs_pgids
                )
                stop_pg_if_running(pgdata)

    def test_early_assertion_failure_on_stubborn_stub_cleans_up_without_records(self) -> None:
        unrelated_same_pg, unrelated_own_sess = self._spawn_unrelated_sentinels()

        with tempfile.TemporaryDirectory(prefix="bs-early-stub-") as tmp:
            stub_dir = Path(tmp)
            direct_port = free_port()
            setsid_port = free_port()
            stub_script = stub_dir / "stub_supervisor.py"
            stub_script.write_text(
                "\n".join(
                    [
                        "import signal, socket, subprocess, sys, time",
                        "signal.signal(signal.SIGTERM, signal.SIG_IGN)",
                        "direct_port, setsid_port = int(sys.argv[1]), int(sys.argv[2])",
                        "listener_code = (",
                        "    'import signal, socket, sys, time; '",
                        "    'signal.signal(signal.SIGTERM, signal.SIG_IGN); '",
                        "    's = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); '",
                        "    's.bind((\"127.0.0.1\", int(sys.argv[1]))); s.listen(5); '",
                        "    'time.sleep(120)'",
                        ")",
                        "subprocess.Popen([sys.executable, '-c', listener_code, str(direct_port)])",
                        "setsid_parent_code = (",
                        "    'import signal, subprocess, sys, time; '",
                        "    'signal.signal(signal.SIGTERM, signal.SIG_IGN); '",
                        "    'subprocess.Popen([sys.executable, \"-c\", sys.argv[1], sys.argv[2]]); '",
                        "    'time.sleep(120)'",
                        ")",
                        "subprocess.Popen(",
                        "    [sys.executable, '-c', setsid_parent_code, listener_code, str(setsid_port)],",
                        "    start_new_session=True,",
                        ")",
                        "time.sleep(120)",
                    ]
                )
                + "\n",
                encoding="utf-8",
            )
            observed_proc: subprocess.Popen[str] | None = None
            obs_root_pid: int | None = None
            obs_root_start: int | None = None
            obs_pids: dict[int, int] = {}
            obs_pgids: set[int] = set()
            try:
                with self.assertRaisesRegex(AssertionError, "forced early stub assertion"):
                    with managed_dev_process(
                        ["python3", str(stub_script), str(direct_port), str(setsid_port)],
                        cwd=stub_dir,
                        graceful_timeout=0.2,
                        escalation_timeout=5.0,
                    ) as tracker:
                        observed_proc = tracker.proc
                        deadline = time.monotonic() + 10.0
                        while time.monotonic() < deadline:
                            if tcp_open("127.0.0.1", direct_port) and tcp_open(
                                "127.0.0.1", setsid_port
                            ):
                                break
                            time.sleep(0.05)
                        self.assertTrue(tcp_open("127.0.0.1", direct_port))
                        self.assertTrue(tcp_open("127.0.0.1", setsid_port))
                        obs_root_pid = tracker.proc.pid
                        obs_root_start, obs_pids, obs_pgids = snapshot_owned_descendants(
                            tracker.proc.pid
                        )
                        self.assertEqual(tracker.owned_pids, {})
                        self.assertEqual(tracker.owned_pgids, set())
                        raise AssertionError("forced early stub assertion")

                assert obs_root_pid is not None
                self.assertFalse(
                    pid_is_alive(obs_root_pid, obs_root_start),
                    "Stubborn SIGTERM-ignoring supervisor remained alive after assertion failure",
                )
                self.assertTrue(
                    wait_tcp_closed("127.0.0.1", direct_port, timeout=3.0),
                    "Direct listener port remained open after stubborn stub assertion failure",
                )
                self.assertTrue(
                    wait_tcp_closed("127.0.0.1", setsid_port, timeout=3.0),
                    "Setsid grandchild port remained open after stubborn stub assertion failure",
                )
                self.assertEqual(
                    alive_owned_processes(obs_pids, obs_pgids, obs_root_start),
                    set(),
                    "Stubborn stub descendants remained alive after assertion failure",
                )
                self.assertIsNone(unrelated_same_pg.poll(), "Unrelated same-PGID sentinel killed")
                self.assertIsNone(
                    unrelated_own_sess.poll(), "Unrelated separate-session sentinel killed"
                )
            finally:
                self._safety_reap_observed(
                    observed_proc, obs_root_pid, obs_root_start, obs_pids, obs_pgids
                )

            # Also verify recorded-descendant safety net when supervisor was already killed.
            direct_port2 = free_port()
            setsid_port2 = free_port()
            obs_root_pid2: int | None = None
            obs_root_start2: int | None = None
            obs_pids2: dict[int, int] = {}
            obs_pgids2: set[int] = set()
            try:
                with self.assertRaisesRegex(AssertionError, "forced post-kill assertion"):
                    with managed_dev_process(
                        ["python3", str(stub_script), str(direct_port2), str(setsid_port2)],
                        cwd=stub_dir,
                        graceful_timeout=0.2,
                        escalation_timeout=5.0,
                    ) as tracker:
                        deadline = time.monotonic() + 10.0
                        while time.monotonic() < deadline:
                            if tcp_open("127.0.0.1", direct_port2) and tcp_open(
                                "127.0.0.1", setsid_port2
                            ):
                                break
                            time.sleep(0.05)
                        self.assertTrue(tcp_open("127.0.0.1", direct_port2))
                        self.assertTrue(tcp_open("127.0.0.1", setsid_port2))
                        obs_root_pid2 = tracker.proc.pid
                        obs_root_start2, obs_pids2, obs_pgids2 = tracker.record_descendants()
                        # Kill supervisor directly so descendants become orphaned before finally.
                        tracker.proc.kill()
                        tracker.proc.wait(timeout=5)
                        raise AssertionError("forced post-kill assertion")

                assert obs_root_pid2 is not None
                self.assertFalse(pid_is_alive(obs_root_pid2, obs_root_start2))
                self.assertTrue(wait_tcp_closed("127.0.0.1", direct_port2, timeout=3.0))
                self.assertTrue(wait_tcp_closed("127.0.0.1", setsid_port2, timeout=3.0))
                self.assertEqual(
                    alive_owned_processes(obs_pids2, obs_pgids2, obs_root_start2),
                    set(),
                    "Already-orphaned recorded descendants were not cleaned up in finally",
                )
                self.assertIsNone(unrelated_same_pg.poll(), "Unrelated same-PGID sentinel killed")
                self.assertIsNone(
                    unrelated_own_sess.poll(), "Unrelated separate-session sentinel killed"
                )
            finally:
                self._safety_reap_observed(
                    None, obs_root_pid2, obs_root_start2, obs_pids2, obs_pgids2
                )

    def test_subprocess_timeout_cleans_up_dev_and_build_descendants(self) -> None:
        assert_dev_supports_state_dir()
        unrelated_same_pg, unrelated_own_sess = self._spawn_unrelated_sentinels()

        # 1. Subprocess timeout via run_owned_command on live tools/dev up (API + Vite).
        with tempfile.TemporaryDirectory(prefix="bs-timeout-dev-") as tmp:
            state_dir = Path(tmp)
            pgdata = state_dir / "postgres"
            api_port = free_port()
            web_port = free_port()
            my_pid = os.getpid()
            before_children = {
                pid for pid, (_, ppid, _, _) in _read_proc_table().items() if ppid == my_pid
            }
            observed: dict[str, object] = {}
            stop_watch = threading.Event()

            def _watch_dev_tree() -> None:
                while not stop_watch.is_set():
                    table = _read_proc_table()
                    new_children = [
                        pid
                        for pid, (st, ppid, _, _) in table.items()
                        if ppid == my_pid and pid not in before_children and st != "Z"
                    ]
                    for cand in new_children:
                        rs, pids, pgids = snapshot_owned_descendants(cand)
                        observed["root_pid"] = cand
                        if observed.get("root_start") is None:
                            observed["root_start"] = rs
                        # Always replace with the latest live tree so transient start_db
                        # (pg_ctl/postgres) children that detach to PID 1 are not retained
                        # as API/Vite descendants once API and Vite are up.
                        observed["pids"] = pids
                        observed["pgids"] = pgids
                        if (
                            pids
                            and pgids
                            and tcp_open("127.0.0.1", api_port)
                            and tcp_open("127.0.0.1", web_port)
                        ):
                            observed["ready_seen"] = True
                            return
                    time.sleep(0.1)

            watcher = threading.Thread(target=_watch_dev_tree, daemon=True)
            watcher.start()
            try:
                with self.assertRaises(subprocess.TimeoutExpired):
                    run_owned_command(
                        [str(DEV_SCRIPT), "up"],
                        cwd=ROOT,
                        env=isolated_env(
                            state_dir,
                            BS_ADDR=f"127.0.0.1:{api_port}",
                            BS_WEB_PORT=str(web_port),
                        ),
                        timeout=12.0,
                        graceful_timeout=7.0,
                        escalation_timeout=5.0,
                    )
                stop_watch.set()
                watcher.join(timeout=2.0)

                self.assertTrue(
                    observed.get("ready_seen"),
                    "Expected tools/dev up to spawn live API+Vite before timeout fired",
                )
                obs_root_pid = observed["root_pid"]
                obs_root_start = observed["root_start"]
                obs_pids = observed["pids"]
                obs_pgids = observed["pgids"]
                assert isinstance(obs_root_pid, int)
                assert isinstance(obs_pids, dict)
                assert isinstance(obs_pgids, set)

                self.assertFalse(
                    pid_is_alive(obs_root_pid, obs_root_start),
                    "tools/dev supervisor remained alive after run_owned_command timeout",
                )
                self.assertTrue(
                    wait_tcp_closed("127.0.0.1", api_port, timeout=3.0),
                    "API port remained open after run_owned_command timeout",
                )
                self.assertTrue(
                    wait_tcp_closed("127.0.0.1", web_port, timeout=3.0),
                    "Vite port remained open after run_owned_command timeout",
                )
                self.assertEqual(
                    alive_owned_processes(obs_pids, obs_pgids, obs_root_start),
                    set(),
                    "Owned API/Vite descendants leaked after run_owned_command timeout",
                )
                self.assertIsNone(unrelated_same_pg.poll(), "Unrelated same-PGID sentinel killed")
                self.assertIsNone(
                    unrelated_own_sess.poll(), "Unrelated separate-session sentinel killed"
                )
                self.assertTrue(
                    pg_is_running(pgdata),
                    "PostgreSQL should remain up until explicit separate stop_pg_if_running",
                )
            finally:
                stop_watch.set()
                watcher.join(timeout=2.0)
                self._safety_reap_observed(
                    None,
                    observed.get("root_pid") if isinstance(observed.get("root_pid"), int) else None,
                    observed.get("root_start")
                    if isinstance(observed.get("root_start"), int)
                    else None,
                    observed.get("pids") if isinstance(observed.get("pids"), dict) else {},
                    observed.get("pgids") if isinstance(observed.get("pgids"), set) else set(),
                )
                stop_pg_if_running(pgdata)

        # 2. Subprocess timeout via run_owned_command on a build-like supervisor with nested
        #    build worker + setsid helper.
        with tempfile.TemporaryDirectory(prefix="bs-timeout-build-") as tmp:
            bdir = Path(tmp)
            build_port = free_port()
            pid_file = bdir / "supervisor.pid"
            build_sup = bdir / "build_sup.py"
            build_sup.write_text(
                "\n".join(
                    [
                        "import os, signal, socket, subprocess, sys, time",
                        "from pathlib import Path",
                        "signal.signal(signal.SIGTERM, signal.SIG_IGN)",
                        "port = int(sys.argv[1])",
                        "pid_file = Path(sys.argv[2])",
                        "worker_code = (",
                        "    'import signal, socket, sys, time; '",
                        "    'signal.signal(signal.SIGTERM, signal.SIG_IGN); '",
                        "    's = socket.socket(); s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1); '",
                        "    's.bind((\"127.0.0.1\", int(sys.argv[1]))); s.listen(5); '",
                        "    'time.sleep(120)'",
                        ")",
                        "builder_code = (",
                        "    'import signal, subprocess, sys, time; '",
                        "    'signal.signal(signal.SIGTERM, signal.SIG_IGN); '",
                        "    'subprocess.Popen([sys.executable, \"-c\", sys.argv[1], sys.argv[2]]); '",
                        "    'time.sleep(120)'",
                        ")",
                        "subprocess.Popen([sys.executable, '-c', builder_code, worker_code, str(port)])",
                        "subprocess.Popen([sys.executable, '-c', 'import signal, time; signal.signal(signal.SIGTERM, signal.SIG_IGN); time.sleep(120)'], start_new_session=True)",
                        "pid_file.write_text(str(os.getpid()), encoding='utf-8')",
                        "time.sleep(120)",
                    ]
                )
                + "\n",
                encoding="utf-8",
            )
            b_observed: dict[str, object] = {}
            stop_b_watch = threading.Event()

            def _watch_build_tree() -> None:
                while not stop_b_watch.is_set():
                    if pid_file.is_file() and tcp_open("127.0.0.1", build_port):
                        try:
                            rpid = int(pid_file.read_text(encoding="utf-8").strip())
                        except ValueError:
                            time.sleep(0.05)
                            continue
                        rs, pids, pgids = snapshot_owned_descendants(rpid)
                        if len(pids) >= 3 and pgids:
                            b_observed["root_pid"] = rpid
                            b_observed["root_start"] = rs
                            b_observed["pids"] = pids
                            b_observed["pgids"] = pgids
                            return
                    time.sleep(0.05)

            b_watcher = threading.Thread(target=_watch_build_tree, daemon=True)
            b_watcher.start()
            try:
                with self.assertRaises(subprocess.TimeoutExpired):
                    run_owned_command(
                        ["python3", str(build_sup), str(build_port), str(pid_file)],
                        cwd=bdir,
                        timeout=1.5,
                        graceful_timeout=0.2,
                        escalation_timeout=5.0,
                    )
                stop_b_watch.set()
                b_watcher.join(timeout=2.0)

                self.assertIn("root_pid", b_observed)
                b_root_pid = b_observed["root_pid"]
                b_root_start = b_observed["root_start"]
                b_pids = b_observed["pids"]
                b_pgids = b_observed["pgids"]
                assert isinstance(b_root_pid, int)
                assert isinstance(b_pids, dict)
                assert isinstance(b_pgids, set)

                self.assertFalse(
                    pid_is_alive(b_root_pid, b_root_start),
                    "Build supervisor remained alive after run_owned_command timeout",
                )
                self.assertTrue(
                    wait_tcp_closed("127.0.0.1", build_port, timeout=3.0),
                    "Build worker port remained open after run_owned_command timeout",
                )
                self.assertEqual(
                    alive_owned_processes(b_pids, b_pgids, b_root_start),
                    set(),
                    "Owned build descendants leaked after run_owned_command timeout",
                )
                self.assertIsNone(unrelated_same_pg.poll(), "Unrelated same-PGID sentinel killed")
                self.assertIsNone(
                    unrelated_own_sess.poll(), "Unrelated separate-session sentinel killed"
                )
            finally:
                stop_b_watch.set()
                b_watcher.join(timeout=2.0)
                self._safety_reap_observed(
                    None,
                    b_observed.get("root_pid")
                    if isinstance(b_observed.get("root_pid"), int)
                    else None,
                    b_observed.get("root_start")
                    if isinstance(b_observed.get("root_start"), int)
                    else None,
                    b_observed.get("pids") if isinstance(b_observed.get("pids"), dict) else {},
                    b_observed.get("pgids") if isinstance(b_observed.get("pgids"), set) else set(),
                )

        # 3. Audit: tools/dev must never be launched via raw subprocess.run in this test module.
        source_text = Path(__file__).read_text(encoding="utf-8")
        self.assertIsNone(
            re.search(r"subprocess\.run\(\s*\[str\(DEV_SCRIPT\)", source_text),
            "tools/dev must use run_owned_command/managed_dev_process instead of subprocess.run",
        )


if __name__ == "__main__":
    unittest.main(verbosity=2)
