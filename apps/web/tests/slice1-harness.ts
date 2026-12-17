// Disposable PostgreSQL + API + static proxy harness for the slice 1 browser suite.
// OS effects go through `HarnessOs` so focused regressions can intercept them.
import { spawn, execFileSync, type ChildProcess } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs';
import { createServer, type Server } from 'node:http';
import { createServer as createNetServer } from 'node:net';
import { extname, isAbsolute, join, resolve } from 'node:path';

export interface HarnessOs {
  env: NodeJS.ProcessEnv;
  mkdtempSync: typeof mkdtempSync;
  rmSync: typeof rmSync;
  execFileSync: typeof execFileSync;
  spawn: typeof spawn;
  fetch: typeof fetch;
  createServer: typeof createServer;
  createNetServer: typeof createNetServer;
}

export const nodeOs: HarnessOs = {
  env: process.env,
  mkdtempSync,
  rmSync,
  execFileSync,
  spawn,
  fetch: (...args) => fetch(...args),
  createServer,
  createNetServer,
};

const repoRoot = resolve('../..');
const buildDir = resolve('build');
const serverBin = resolve(repoRoot, 'target/debug/black-shores');

const mimeTypes: Record<string, string> = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'application/javascript; charset=utf-8',
  '.mjs': 'application/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json; charset=utf-8',
  '.svg': 'image/svg+xml',
  '.woff2': 'font/woff2',
  '.png': 'image/png',
};

function createWebProxy(os: HarnessOs, apiOrigin: () => string): Server {
  return os.createServer(async (req, res) => {
    try {
      const reqUrl = new URL(req.url || '/', 'http://127.0.0.1');
      if (reqUrl.pathname.startsWith('/api/')) {
        const chunks: Buffer[] = [];
        for await (const chunk of req) chunks.push(Buffer.from(chunk));
        const body = chunks.length ? Buffer.concat(chunks) : undefined;
        // Like a same-origin reverse proxy passing Host through: this site's own Origin maps
        // to the API host, any other Origin is forwarded unchanged and rejected upstream.
        const own = `http://${req.headers.host}`;
        const origin = req.headers.origin ? String(req.headers.origin) : undefined;
        const forwarded: Record<string, string> = {};
        for (const name of [
          'content-type',
          'accept',
          'authorization',
          'cookie',
          'x-requested-with',
          'user-agent',
        ]) {
          if (req.headers[name]) forwarded[name] = String(req.headers[name]);
        }
        if (origin) forwarded.origin = origin === own ? apiOrigin() : origin;
        const upstream = await os.fetch(apiOrigin() + reqUrl.pathname + reqUrl.search, {
          method: req.method,
          headers: forwarded,
          body: req.method && ['GET', 'HEAD'].includes(req.method) ? undefined : body,
        });
        const headers: Record<string, string | string[]> = {};
        upstream.headers.forEach((value, key) => {
          if (!['transfer-encoding', 'set-cookie'].includes(key.toLowerCase())) headers[key] = value;
        });
        const cookies = upstream.headers.getSetCookie?.() ?? [];
        if (cookies.length) headers['set-cookie'] = cookies;
        res.writeHead(upstream.status, headers);
        const buf = Buffer.from(await upstream.arrayBuffer());
        res.end(buf);
        return;
      }

      const rel = reqUrl.pathname === '/' ? 'index.html' : reqUrl.pathname.replace(/^\/+/, '');
      let filePath = resolve(buildDir, rel);
      if (!filePath.startsWith(buildDir) || !existsSync(filePath) || statSync(filePath).isDirectory()) {
        filePath = resolve(buildDir, 'index.html');
      }
      const bytes = readFileSync(filePath);
      res.writeHead(200, {
        'content-type': mimeTypes[extname(filePath)] || 'application/octet-stream',
      });
      res.end(bytes);
    } catch (err) {
      res.writeHead(502, { 'content-type': 'application/json' });
      res.end(JSON.stringify({ error: 'proxy_error', message: String(err) }));
    }
  });
}

/** Binds an already owned proxy; `owned` is checked again if the bind completes late. */
function listenWebProxy(server: Server, owned: () => boolean): Promise<string> {
  return new Promise((resolveUrl, reject) => {
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      // The harness gave up on this bind and already released the server: close it again.
      if (!owned()) return void server.close();
      const addr = server.address();
      if (!addr || typeof addr === 'string') return reject(new Error('Failed to bind proxy port'));
      resolveUrl(`http://127.0.0.1:${addr.port}`);
    });
  });
}

function freePort(os: HarnessOs): Promise<number> {
  return new Promise((resolvePort, reject) => {
    const probe = os.createNetServer();
    probe.once('error', reject);
    probe.listen(0, '127.0.0.1', () => {
      const addr = probe.address();
      const port = addr && typeof addr !== 'string' ? addr.port : 0;
      probe.close(() => (port ? resolvePort(port) : reject(new Error('No free port'))));
    });
  });
}

export interface HarnessTimeouts {
  /** Wait for the API to print its bound address (includes migrations). */
  bindMs: number;
  /** Wait for /api/ready once bound. */
  readyMs: number;
  /** Grace period after SIGINT before SIGKILL. */
  graceMs: number;
  /** Wait for the exit after SIGKILL. */
  killMs: number;
  /** Wait for the static proxy to bind or to close. */
  proxyMs: number;
}

const DEFAULT_TIMEOUTS: HarnessTimeouts = {
  bindMs: 30_000,
  readyMs: 15_000,
  graceMs: 3_000,
  killMs: 5_000,
  proxyMs: 5_000,
};
const PG_TIMEOUT_MS = 60_000;

function isRunning(proc: ChildProcess | undefined): proc is ChildProcess {
  // A failed spawn has no pid; a crashed child has exitCode or signalCode set.
  return proc?.pid !== undefined && proc.exitCode === null && proc.signalCode === null;
}

function within<T>(promise: Promise<T>, ms: number, message: string): Promise<T> {
  let timer: NodeJS.Timeout | undefined;
  const expired = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error(message)), ms);
  });
  return Promise.race([promise, expired]).finally(() => clearTimeout(timer));
}

/** SIGINT, then SIGKILL after the grace period; settles only once the child has exited. */
async function stopChild(proc: ChildProcess | undefined, t: HarnessTimeouts) {
  if (!isRunning(proc)) return;
  const exited = new Promise<void>((done) => proc.once('exit', () => done()));
  proc.kill('SIGINT');
  try {
    await within(exited, t.graceMs, 'grace period expired');
  } catch {
    proc.kill('SIGKILL');
    await within(exited, t.killMs, `black-shores pid ${proc.pid} did not exit after SIGKILL`);
  }
}

const PG_SOCKET = '.s.PGSQL.5432';
// sun_path holds 108 bytes including the terminating NUL; keep a byte of margin.
const MAX_SOCKET_PATH_BYTES = 106;
const LOCAL_ONLY_PROXY = 'http://127.0.0.1:1';
const NO_PROXY = '127.0.0.1,localhost,::1';

// POSIX portable filename characters plus '/'. pg_ctl passes `-o` (which embeds the root as
// the socket directory) through a shell, so anything else in TMPDIR is refused, not quoted.
const PORTABLE_PATH = /^[A-Za-z0-9/._-]+$/;

/**
 * mkdtemp prefix under TMPDIR; refuses the implicit /tmp fallback of os.tmpdir().
 * Throws before any OS effect unless TMPDIR is absolute, uses only A-Z a-z 0-9 / . _ -
 * and leaves room for the PostgreSQL socket path.
 */
function scratchPrefix(env: NodeJS.ProcessEnv): string {
  const base = env.TMPDIR;
  if (!base || !isAbsolute(base)) {
    throw new Error('TMPDIR must name an absolute scratch directory; refusing to fall back to /tmp');
  }
  const prefix = join(resolve(base), 'bs1-');
  if (!PORTABLE_PATH.test(prefix)) {
    throw new Error(
      `TMPDIR ${JSON.stringify(base)} contains an unsupported character; use only A-Z a-z 0-9 / . _ -`,
    );
  }
  // mkdtemp appends six characters; the root doubles as the PostgreSQL socket directory.
  const socket = join(`${prefix}XXXXXX`, PG_SOCKET);
  if (Buffer.byteLength(socket) > MAX_SOCKET_PATH_BYTES) {
    throw new Error(
      `PostgreSQL socket path ${socket} would exceed ${MAX_SOCKET_PATH_BYTES} bytes; use a shorter TMPDIR`,
    );
  }
  return prefix;
}

/**
 * Environment for every harness child: inherited tools (PATH, HOME, ...) without
 * Black Shores, libpq or proxy overrides, pinned to the owned root and local-only proxies.
 */
function childEnv(inherited: NodeJS.ProcessEnv, root: string, extra: NodeJS.ProcessEnv = {}) {
  const env: NodeJS.ProcessEnv = {};
  for (const [key, value] of Object.entries(inherited)) {
    if (value === undefined || /^(BS_|PG)/.test(key) || /_proxy$/i.test(key)) continue;
    env[key] = value;
  }
  for (const key of ['HTTP_PROXY', 'HTTPS_PROXY', 'ALL_PROXY']) {
    env[key] = env[key.toLowerCase()] = LOCAL_ONLY_PROXY;
  }
  env.NO_PROXY = env.no_proxy = NO_PROXY;
  return {
    ...env,
    BS_STATE_DIR: root,
    BS_SOCKET: root,
    PGDATA: join(root, 'pg'),
    // Browser-managed coordinator settings (ADR-0023) live in the scratch root.
    BS_CONFIG_DIR: root,
    BS_FIXTURES: 'demo',
    BS_AUTH_MODE: 'local_test_stub',
    ...extra,
  };
}

function errorList(error: unknown): unknown[] {
  return error instanceof AggregateError ? error.errors : [error];
}

/**
 * Owns one scratch root under TMPDIR holding the PostgreSQL cluster, its socket and log.
 * `start` tears down whatever it brought up if any step fails; `stop` is idempotent and
 * only removes the root once the API and PostgreSQL are known to be stopped.
 */
export class Harness {
  root = '';
  pgData = '';
  apiOrigin = '';
  apiProc: ChildProcess | undefined;
  webServer: Server | undefined;
  baseUrl = '';
  /** PostgreSQL may be running from `pgData` (set before `pg_ctl start` is attempted). */
  dbStarted = false;
  private os: HarnessOs;
  private timeouts: HarnessTimeouts;

  constructor(os: HarnessOs = nodeOs, timeouts: Partial<HarnessTimeouts> = {}) {
    this.os = os;
    this.timeouts = { ...DEFAULT_TIMEOUTS, ...timeouts };
  }

  async start() {
    // A failed stop can clear the root yet keep the proxy (or API/DB) owned for a retry.
    if (this.root || this.webServer || this.apiProc || this.dbStarted) {
      throw new Error(
        `Harness still owns resources from a previous run (${this.root || 'root removed'}); stop() must succeed first`,
      );
    }
    try {
      await this.boot();
    } catch (error) {
      try {
        await this.stop();
      } catch (cleanupError) {
        throw new AggregateError(
          [error, ...errorList(cleanupError)],
          `Harness startup failed (${String(error)}) and cleanup failed too`,
          { cause: error },
        );
      }
      throw error;
    }
  }

  private async boot() {
    const os = this.os;
    const prefix = scratchPrefix(os.env);
    this.root = os.mkdtempSync(prefix);
    this.pgData = join(this.root, 'pg');
    const env = childEnv(os.env, this.root);
    // Always rebuild: an existing binary may predate the current sources.
    os.execFileSync('cargo', ['build', '--locked'], { cwd: repoRoot, env, stdio: 'inherit' });
    // Assigned per run so the test never reaches a `tools/dev` server on the default port.
    this.apiOrigin = `http://127.0.0.1:${await freePort(os)}`;
    const pgOpts = { env, stdio: 'ignore', timeout: PG_TIMEOUT_MS } as const;
    os.execFileSync(
      'initdb',
      ['-U', 'shores', '-A', 'trust', '--locale=C', '--encoding=UTF8', '-D', this.pgData],
      pgOpts,
    );
    // A failed or timed-out `pg_ctl start` can still leave a postmaster running.
    this.dbStarted = true;
    os.execFileSync(
      'pg_ctl',
      [
        '-D',
        this.pgData,
        '-l',
        join(this.root, 'postgres.log'),
        '-o',
        `-c listen_addresses='' -p 5432 -k '${this.root}'`,
        '-w',
        'start',
      ],
      pgOpts,
    );
    await this.startApi();
    // Owned from creation, so stop() closes it even if the bind fails or never completes.
    const server = createWebProxy(os, () => this.apiOrigin);
    this.webServer = server;
    this.baseUrl = await within(
      listenWebProxy(server, () => this.webServer === server),
      this.timeouts.proxyMs,
      'Timed out binding the static proxy',
    );
  }

  /** Extra API environment, e.g. required authentication without fixtures. */
  apiEnv: NodeJS.ProcessEnv = {};

  /** Runs an operator subcommand of the API binary against this harness database. */
  cli(args: string[], input?: string): string {
    return String(
      this.os.execFileSync(serverBin, args, {
        cwd: repoRoot,
        env: childEnv(this.os.env, this.root, this.apiEnv),
        input,
        stdio: ['pipe', 'pipe', 'pipe'],
        timeout: 30_000,
      }),
    ).trim();
  }

  async startApi() {
    // Proxies point nowhere so the API cannot reach external providers.
    const env = childEnv(this.os.env, this.root, {
      ...this.apiEnv,
      BS_ADDR: this.apiOrigin.slice('http://'.length),
    });
    const proc = this.os.spawn(serverBin, [], { cwd: repoRoot, env, stdio: 'pipe' });
    this.apiProc = proc;
    let stderr = '';
    let stdout = '';
    let onBound = () => {};
    const bound = new Promise<void>((resolve) => (onBound = resolve));
    proc.stdout?.on('data', (chunk) => {
      stdout += String(chunk);
      if (stdout.includes('Black Shores API on')) onBound();
    });
    proc.stderr?.on('data', (chunk) => {
      stderr += String(chunk);
    });
    const failed = new Promise<never>((_, reject) => {
      // Spawn failures arrive as 'error' events, possibly without any 'exit'.
      proc.on('error', reject);
      proc.once('exit', (code, signal) => {
        reject(
          new Error(
            `black-shores exited before ready (code=${code}, signal=${signal}): ${stderr.trim()}`,
          ),
        );
      });
    });
    // A later exit is reported by stop(), not as an unhandled rejection.
    failed.catch(() => {});
    await within(
      Promise.race([bound, failed]),
      this.timeouts.bindMs,
      'Timed out waiting for black-shores to report its bound address',
    );
    await Promise.race([this.waitForReady(proc), failed]);
  }

  private async waitForReady(proc: ChildProcess) {
    const deadline = Date.now() + this.timeouts.readyMs;
    while (Date.now() < deadline && isRunning(proc)) {
      try {
        const res = await this.os.fetch(`${this.apiOrigin}/api/ready`, {
          signal: AbortSignal.timeout(1000),
        });
        if (res.ok && (await res.text()) === 'ready') return;
      } catch {
        // Server still booting
      }
      await new Promise((r) => setTimeout(r, 100));
    }
    throw new Error('Timed out waiting for /api/ready');
  }

  async restartApi() {
    await stopChild(this.apiProc, this.timeouts);
    this.apiProc = undefined;
    await this.startApi();
  }

  /** Stops owned processes, then removes the owned root; throws if anything may survive. */
  async stop() {
    const errors: unknown[] = [];
    try {
      await stopChild(this.apiProc, this.timeouts);
      this.apiProc = undefined;
    } catch (error) {
      errors.push(error);
    }
    await this.stopProxy(errors);
    if (this.dbStarted && this.stopDb(errors)) this.dbStarted = false;
    if (this.root) {
      if (this.apiProc || this.dbStarted) {
        errors.push(new Error(`Left ${this.root} in place because an owned process may be running`));
      } else {
        try {
          this.os.rmSync(this.root, { recursive: true, force: true });
          this.root = '';
          this.pgData = '';
        } catch (error) {
          errors.push(error);
        }
      }
    }
    if (errors.length) {
      throw new AggregateError(errors, `Harness cleanup failed: ${errors.map(String).join('; ')}`);
    }
  }

  /** Bounded, best-effort close; keeps the handle (for a later retry) unless known closed. */
  private async stopProxy(errors: unknown[]) {
    const server = this.webServer;
    if (!server) return;
    // A synchronous throw from close() rejects `closed` instead of escaping.
    const closed = new Promise<void>((done, fail) =>
      server.close((error) => (error ? fail(error) : done())),
    );
    try {
      server.closeAllConnections();
    } catch (error) {
      errors.push(error);
    }
    try {
      await within(closed, this.timeouts.proxyMs, 'Timed out closing the static proxy');
      this.webServer = undefined;
    } catch (error) {
      const code = (error as { code?: string }).code;
      if (code === 'ERR_SERVER_NOT_RUNNING' && server.listening === false) {
        this.webServer = undefined;
        return;
      }
      errors.push(error, new Error(`Static proxy ${this.baseUrl} may still be listening`));
    }
  }

  /** Returns true once the owned cluster is known not to be running. */
  private stopDb(errors: unknown[]): boolean {
    const opts = {
      env: childEnv(this.os.env, this.root),
      stdio: 'ignore',
      timeout: PG_TIMEOUT_MS,
    } as const;
    try {
      this.os.execFileSync('pg_ctl', ['-D', this.pgData, '-m', 'fast', '-w', 'stop'], opts);
      return true;
    } catch (stopError) {
      // `pg_ctl stop` also fails when nothing is running; `status` tells the cases apart.
      const statusErrors: unknown[] = [];
      try {
        this.os.execFileSync('pg_ctl', ['-D', this.pgData, 'status'], opts);
      } catch (statusError) {
        // Only 3 proves no server is running. 4 (inaccessible data directory), a timeout or a
        // spawn failure leaves the cluster state unknown.
        if ((statusError as { status?: number }).status === 3) return true;
        statusErrors.push(statusError);
      }
      errors.push(
        stopError,
        ...statusErrors,
        new Error(`PostgreSQL from ${this.pgData} may still be running`),
      );
      return false;
    }
  }
}
