// Focused regressions for the disposable slice 1 API harness.
// Run from apps/web inside `nix develop`: node --test tests/slice1-harness.test.ts
// Fake-OS tests replace every OS effect with an in-memory fake, so they create no files,
// processes, sockets or database state. The final "real:" probes run the actual stack in
// a harness-owned root under TMPDIR.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { EventEmitter } from 'node:events';
import { existsSync, mkdtempSync, readdirSync, readFileSync } from 'node:fs';
import { createServer, type Server } from 'node:http';
import { connect, type AddressInfo } from 'node:net';
import { join } from 'node:path';
import { Harness, nodeOs, type HarnessOs } from './slice1-harness.ts';

const SCRATCH = '/fake/scratch/nix-shell.abc123';

type Call = { file: string; args: string[]; env: Record<string, string | undefined> };

class FakeChild extends EventEmitter {
  stdout = new EventEmitter();
  stderr = new EventEmitter();
  pid: number | undefined = 4242;
  exitCode: number | null = null;
  signalCode: string | null = null;
  signals: string[] = [];
  exitOn: string[] = ['SIGINT'];
  autoBind = true;
  events: string[];
  constructor(events: string[]) {
    super();
    this.events = events;
  }
  kill(signal: string) {
    this.signals.push(signal);
    this.events.push(`kill:${signal}`);
    if (this.exitOn.includes(signal)) {
      setImmediate(() => this.exit(null, signal));
    }
    return true;
  }
  exit(code: number | null, signal: string | null) {
    this.exitCode = code;
    this.signalCode = signal;
    this.events.push('api-exit');
    this.emit('exit', code, signal);
  }
}

type FakeOpts = {
  /** Inspect or fail (by throwing) an execFileSync call. */
  exec?: (call: Call) => void;
  /** Customize a spawned API child; clear `autoBind` to suppress the bound line. */
  onSpawn?: (child: FakeChild) => void;
  /** Make the static proxy fail to bind. */
  proxyError?: Error;
  /** Customize the fake static proxy server after creation. */
  onProxy?: (server: FakeServer) => void;
  ready?: () => Response;
};

type FakeServer = EventEmitter & Record<string, unknown>;

function execError(status: number, message: string) {
  return Object.assign(new Error(message), { status });
}

function fakeOs(env: Record<string, string | undefined> = {}, opts: FakeOpts = {}) {
  const log = {
    mkdtemp: [] as string[],
    rm: [] as string[],
    exec: [] as Call[],
    spawn: [] as Call[],
    calls: [] as Call[],
    children: [] as FakeChild[],
    events: [] as string[],
  };
  const fakeListener = (port: number, error?: Error) => {
    const server = new EventEmitter() as FakeServer;
    server.listen = (_p: number, _h: string, cb: () => void) =>
      setImmediate(() => (error ? server.emit('error', error) : cb()));
    server.address = () => ({ port });
    server.close = (cb?: () => void) =>
      setImmediate(() => {
        log.events.push(`close:${port}`);
        cb?.();
      });
    server.closeAllConnections = () => {};
    return server;
  };
  const os = {
    env: { HOME: '/fake/home', PATH: '/fake/bin', TMPDIR: SCRATCH, ...env },
    mkdtempSync: (prefix: string) => {
      log.mkdtemp.push(prefix);
      return `${prefix}AAAAAA`;
    },
    rmSync: (path: string) => {
      log.rm.push(path);
      log.events.push('rm');
    },
    execFileSync: (file: string, args: string[], o: { env?: Call['env'] } = {}) => {
      const call = { file, args, env: { ...(o.env ?? {}) } };
      log.exec.push(call);
      log.calls.push(call);
      const action = args.find((a) => ['start', 'stop', 'status'].includes(a));
      log.events.push(file === 'pg_ctl' ? `pg_ctl:${action}` : file);
      opts.exec?.(call);
      return Buffer.alloc(0);
    },
    spawn: (file: string, args: string[], o: { env?: Call['env'] } = {}) => {
      const call = { file, args, env: { ...(o.env ?? {}) } };
      log.spawn.push(call);
      log.calls.push(call);
      log.events.push('spawn');
      const child = new FakeChild(log.events);
      log.children.push(child);
      opts.onSpawn?.(child);
      setImmediate(() => {
        if (child.autoBind) {
          child.stdout.emit('data', 'Black Shores API on http://127.0.0.1:39999/api/ready\n');
        }
      });
      return child;
    },
    fetch: async () => (opts.ready ? opts.ready() : new Response('ready')),
    createServer: () => {
      const server = fakeListener(40001, opts.proxyError);
      opts.onProxy?.(server);
      return server;
    },
    createNetServer: () => fakeListener(39999),
  };
  return { os, log };
}

type FakeOs = ReturnType<typeof fakeOs>['os'];

const FAST = { bindMs: 60, readyMs: 60, graceMs: 30, killMs: 60, proxyMs: 60 };

function createHarness(os: FakeOs) {
  return new Harness(os as unknown as HarnessOs, FAST);
}

function withinMs<T>(promise: Promise<T>, ms: number): Promise<T> {
  return Promise.race([
    promise,
    new Promise<never>((_, reject) =>
      setTimeout(() => reject(new Error(`still pending after ${ms}ms`)), ms).unref(),
    ),
  ]);
}

/** Asserts the harness tore everything down in a safe order after a failure. */
function assertCleanedUp(log: ReturnType<typeof fakeOs>['log']) {
  const { events } = log;
  const pgStop = events.lastIndexOf('pg_ctl:stop');
  assert.ok(pgStop !== -1, `postgres must be stopped: ${events.join(' ')}`);
  assert.deepEqual(log.rm, [ROOT], 'only the owned root is removed');
  assert.ok(events.indexOf('rm') > pgStop, 'scratch is removed only after postgres stops');
  if (log.children.length) {
    assert.ok(events.indexOf('rm') > events.lastIndexOf('api-exit'), 'rm only after API exit');
  }
}

const ROOT = `${SCRATCH}/bs1-AAAAAA`;
const LOCAL_ONLY = 'http://127.0.0.1:1';

// Inherited values that must never reach a harness child process.
const HOSTILE_ENV = {
  BS_STATE_DIR: '/sentinel/state',
  BS_SOCKET: '/sentinel/socket',
  BS_ADDR: '0.0.0.0:3210',
  BS_WEB_DIR: '/sentinel/web',
  BS_WEB_PORT: '5173',
  PGDATA: '/sentinel/pgdata',
  PGHOST: '/sentinel/socket',
  PGPORT: '5999',
  PGUSER: 'intruder',
  PGDATABASE: 'live',
  http_proxy: 'http://proxy.invalid:8080',
  https_proxy: 'http://proxy.invalid:8080',
  all_proxy: 'socks5://proxy.invalid:1080',
  no_proxy: '*',
};

function flag(args: string[], name: string) {
  const i = args.indexOf(name);
  return i === -1 ? undefined : args[i + 1];
}

test('refuses to start without TMPDIR instead of falling back to /tmp', async () => {
  const { os, log } = fakeOs({ TMPDIR: undefined });
  const harness = createHarness(os);
  await assert.rejects(harness.start(), /TMPDIR/);
  assert.deepEqual(log.mkdtemp, []);
  assert.deepEqual(log.spawn, []);
  assert.ok(!log.exec.some((c) => c.file !== 'cargo'), 'no database command may run');
});

test('refuses a TMPDIR whose PostgreSQL socket path would exceed 106 bytes', async () => {
  const { os, log } = fakeOs({ TMPDIR: `/fake/${'x'.repeat(80)}` });
  const harness = createHarness(os);
  await assert.rejects(harness.start(), /socket path/);
  assert.deepEqual(log.mkdtemp, []);
  assert.deepEqual(log.spawn, []);
});

// pg_ctl hands `-o` to a shell, so the root (TMPDIR + bs1-XXXXXX) must hold no shell syntax.
// Only fake OS: these payloads never reach a real mkdir, exec or spawn.
for (const tmpdir of [
  "/fake/scratch/it's",
  "/fake/scratch/x';touch pwned;'",
  '/fake/scratch/a b',
  '/fake/scratch/$(id)',
  '/fake/scratch/`id`',
  '/fake/scratch/a;b',
  '/fake/scratch/a&b',
  '/fake/scratch/a|b',
  '/fake/scratch/a"b',
  '/fake/scratch/a\\b',
  '/fake/scratch/a*b',
  '/fake/scratch/a\nb',
  '/fake/scratch/café',
]) {
  test(`refuses TMPDIR ${JSON.stringify(tmpdir)} before any OS effect`, async () => {
    const { os, log } = fakeOs({ TMPDIR: tmpdir });
    const harness = createHarness(os);
    await assert.rejects(withinMs(harness.start(), 1000), /TMPDIR .*unsupported character/);
    assert.deepEqual(log.mkdtemp, [], 'no scratch directory created');
    assert.deepEqual(log.exec, [], 'no command executed');
    assert.deepEqual(log.spawn, [], 'no process spawned');
    assert.deepEqual(log.rm, [], 'nothing removed');
    assert.deepEqual(log.events, [], 'no OS effect at all');
    assert.equal(harness.root, '');
  });
}

test('standard scratch and Nix-shell TMPDIRs remain supported', async () => {
  for (const tmpdir of [
    '/run/user/1000',
    '/run/user/1000/nix-shell.Ab12_c-3',
    '/fake/scratch/nix-shell-123-0/',
  ]) {
    const { os, log } = fakeOs({ TMPDIR: tmpdir });
    const harness = createHarness(os);
    await withinMs(harness.start(), 1000);
    await withinMs(harness.stop(), 1000);
    assert.equal(log.mkdtemp.length, 1, tmpdir);
  }
});

test('postgres data, socket and log stay inside the owned scratch root', async () => {
  const { os, log } = fakeOs();
  const harness = createHarness(os);
  await harness.start();
  await harness.stop();
  const pg = log.exec.filter((c) => c.file === 'initdb' || c.file === 'pg_ctl');
  assert.ok(pg.length >= 3, 'initdb, pg_ctl start and pg_ctl stop expected');
  for (const call of pg) {
    assert.ok(flag(call.args, '-D')?.startsWith(`${ROOT}/`), `${call.file} -D outside root`);
  }
  const start = pg.find((c) => c.args.includes('start'))!;
  assert.match(flag(start.args, '-o')!, new RegExp(`-k '${ROOT}'`));
  assert.ok(flag(start.args, '-l')!.startsWith(`${ROOT}/`));
  assert.ok(Buffer.byteLength(`${ROOT}/.s.PGSQL.5432`) < 107);
});

test('every child process gets an explicit scrubbed environment', async () => {
  const { os, log } = fakeOs(HOSTILE_ENV);
  const harness = createHarness(os);
  await harness.start();
  await harness.stop();
  const calls = log.calls;
  assert.deepEqual(
    calls.map((c) => c.file.split('/').pop()),
    ['cargo', 'initdb', 'pg_ctl', 'black-shores', 'pg_ctl'],
  );
  for (const { file, env } of calls) {
    const name = file.split('/').pop();
    assert.equal(env.PATH, '/fake/bin', `${name} keeps PATH`);
    assert.equal(env.HOME, '/fake/home', `${name} keeps HOME`);
    for (const key of ['BS_WEB_DIR', 'BS_WEB_PORT', 'PGHOST', 'PGPORT', 'PGUSER', 'PGDATABASE']) {
      assert.equal(env[key], undefined, `${name} must not inherit ${key}`);
    }
    for (const key of ['HTTP_PROXY', 'HTTPS_PROXY', 'ALL_PROXY']) {
      assert.equal(env[key], LOCAL_ONLY, `${name} ${key}`);
      assert.equal(env[key.toLowerCase()], LOCAL_ONLY, `${name} ${key.toLowerCase()}`);
    }
    assert.equal(env.NO_PROXY, '127.0.0.1,localhost,::1', `${name} NO_PROXY`);
    assert.equal(env.no_proxy, '127.0.0.1,localhost,::1', `${name} no_proxy`);
    assert.equal(env.BS_STATE_DIR, ROOT, `${name} BS_STATE_DIR`);
    assert.equal(env.PGDATA, `${ROOT}/pg`, `${name} PGDATA`);
    assert.equal(env.BS_SOCKET, ROOT, `${name} BS_SOCKET`);
  }
  const api = log.spawn[0];
  assert.match(api.env.BS_ADDR!, /^127\.0\.0\.1:39999$/);
  for (const { env } of log.exec) assert.equal(env.BS_ADDR, undefined);
});

test('scratch is created under TMPDIR, never a hardcoded /tmp prefix', async () => {
  const { os, log } = fakeOs();
  const harness = createHarness(os);
  await harness.start();
  await harness.stop();
  assert.equal(log.mkdtemp.length, 1);
  assert.ok(
    log.mkdtemp[0].startsWith(`${SCRATCH}/`),
    `expected scratch under ${SCRATCH}, got ${log.mkdtemp[0]}`,
  );
});

// --- Startup failure cleanup -------------------------------------------------------------

test('pg_ctl start failure stops the owned cluster and removes scratch, then rethrows', async () => {
  const boom = execError(1, 'pg_ctl: server did not start in time');
  const { os, log } = fakeOs(
    {},
    {
      exec: (c) => {
        if (c.file === 'pg_ctl' && c.args.includes('start')) throw boom;
        if (c.file === 'pg_ctl' && c.args.includes('stop')) throw execError(1, 'not running');
        if (c.file === 'pg_ctl' && c.args.includes('status')) throw execError(3, 'no server');
      },
    },
  );
  const harness = createHarness(os);
  await assert.rejects(withinMs(harness.start(), 1000), (err) => err === boom);
  assert.deepEqual(log.spawn, []);
  assertCleanedUp(log);
});

test('API exit before ready after DB start cleans up and propagates the API failure', async () => {
  const { os, log } = fakeOs(
    {},
    {
      onSpawn: (child) => {
        child.autoBind = false;
        setImmediate(() => {
          child.stderr.emit('data', 'migration failed');
          child.exit(1, null);
        });
      },
    },
  );
  const harness = createHarness(os);
  await assert.rejects(withinMs(harness.start(), 1000), /exited before ready.*migration failed/);
  assertCleanedUp(log);
  assert.equal(harness.apiProc, undefined);
});

test('API spawn error event is reported and cleaned up instead of crashing', async () => {
  const enoent = Object.assign(new Error('spawn black-shores ENOENT'), { code: 'ENOENT' });
  const { os, log } = fakeOs(
    {},
    {
      onSpawn: (child) => {
        child.autoBind = false;
        child.pid = undefined;
        setImmediate(() => child.emit('error', enoent));
      },
    },
  );
  const harness = createHarness(os);
  await assert.rejects(withinMs(harness.start(), 1000), (err) => err === enoent);
  assertCleanedUp(log);
  assert.deepEqual(log.children[0].signals, [], 'a never-started child is not signalled');
});

test('API that never prints its bound address times out, is stopped and cleaned up', async () => {
  const { os, log } = fakeOs({}, { onSpawn: (child) => (child.autoBind = false) });
  const harness = createHarness(os);
  await assert.rejects(withinMs(harness.start(), 1000), /Timed out .*bound/);
  assert.deepEqual(log.children[0].signals, ['SIGINT']);
  assertCleanedUp(log);
});

test('API that never reports ready times out, is stopped and cleaned up', async () => {
  const { os, log } = fakeOs({}, { ready: () => new Response('starting', { status: 503 }) });
  const harness = createHarness(os);
  await assert.rejects(withinMs(harness.start(), 1000), /Timed out waiting for \/api\/ready/);
  assert.deepEqual(log.children[0].signals, ['SIGINT']);
  assertCleanedUp(log);
});

test('proxy bind failure stops the running API and DB, then propagates the bind error', async () => {
  const inUse = Object.assign(new Error('listen EADDRINUSE'), { code: 'EADDRINUSE' });
  const { os, log } = fakeOs({}, { proxyError: inUse });
  const harness = createHarness(os);
  await assert.rejects(withinMs(harness.start(), 1000), (err) => err === inUse);
  assert.deepEqual(log.children[0].signals, ['SIGINT']);
  assertCleanedUp(log);
  assert.equal(harness.webServer, undefined);
});

test('proxy bind that never completes times out and the owned listener is closed', async () => {
  let lateBind = () => {};
  const { os, log } = fakeOs(
    {},
    {
      onProxy: (server) => (server.listen = (_p: number, _h: string, cb: () => void) => (lateBind = cb)),
    },
  );
  const harness = createHarness(os);
  await assert.rejects(withinMs(harness.start(), 1000), /Timed out .*proxy/);
  assert.deepEqual(log.children[0].signals, ['SIGINT']);
  assert.ok(log.events.includes('close:40001'), `owned proxy closed: ${log.events.join(' ')}`);
  assert.equal(harness.webServer, undefined);
  assertCleanedUp(log);
  // A bind that completes after the harness gave up must not leave a listener behind.
  const closes = log.events.filter((e) => e === 'close:40001').length;
  lateBind();
  await new Promise((r) => setImmediate(r));
  assert.equal(log.events.filter((e) => e === 'close:40001').length, closes + 1);
});

test('cleanup failure is reported with the original error and keeps data of a live cluster', async () => {
  const { os, log } = fakeOs(
    {},
    {
      onSpawn: (child) => {
        child.autoBind = false;
        setImmediate(() => child.exit(2, null));
      },
      exec: (c) => {
        if (c.file === 'pg_ctl' && c.args.includes('stop')) throw execError(1, 'stop timed out');
        // status exit 0: the postmaster is still running.
      },
    },
  );
  const harness = createHarness(os);
  const err = await withinMs(harness.start(), 1000).then(
    () => assert.fail('start should fail'),
    (e: unknown) => e,
  );
  assert.ok(err instanceof AggregateError, `expected AggregateError, got ${err}`);
  assert.match(String(err.errors[0]), /exited before ready/, 'original failure comes first');
  assert.match(err.message, /cleanup/i);
  assert.ok(
    err.errors.some((e: unknown) => /still running|stop timed out/.test(String(e))),
    'cleanup failure is visible',
  );
  assert.deepEqual(log.rm, [], 'never remove data underneath a running postgres');
  assert.ok(log.events.includes('pg_ctl:status'), 'cluster state is checked before removal');
});

// --- Stop semantics ----------------------------------------------------------------------

test('stop returns promptly for an API child that already died from a signal', async () => {
  const { os, log } = fakeOs();
  const harness = createHarness(os);
  await harness.start();
  log.children[0].exit(null, 'SIGKILL');
  await withinMs(harness.stop(), 500);
  assert.deepEqual(log.children[0].signals, []);
  assertCleanedUp(log);
});

test('stop escalates to SIGKILL and waits for the exit before removing scratch', async () => {
  const { os, log } = fakeOs({}, { onSpawn: (child) => (child.exitOn = ['SIGKILL']) });
  const harness = createHarness(os);
  await harness.start();
  await withinMs(harness.stop(), 1000);
  assert.deepEqual(log.children[0].signals, ['SIGINT', 'SIGKILL']);
  assertCleanedUp(log);
});

test('an API child that survives SIGKILL fails stop and keeps scratch', async () => {
  const { os, log } = fakeOs({}, { onSpawn: (child) => (child.exitOn = []) });
  const harness = createHarness(os);
  await harness.start();
  await assert.rejects(withinMs(harness.stop(), 1000), /did not exit/);
  assert.deepEqual(log.rm, []);
});

test('pg_ctl stop failure with a running cluster keeps data; a later stop retries', async () => {
  let failStop = true;
  const { os, log } = fakeOs(
    {},
    {
      exec: (c) => {
        if (failStop && c.file === 'pg_ctl' && c.args.includes('stop')) {
          throw execError(1, 'server does not shut down');
        }
      },
    },
  );
  const harness = createHarness(os);
  await harness.start();
  await assert.rejects(withinMs(harness.stop(), 1000), /still running|does not shut down/);
  assert.deepEqual(log.rm, []);
  failStop = false;
  await withinMs(harness.stop(), 1000);
  assert.deepEqual(log.rm, [ROOT]);
});

// pg_ctl status exit 3 alone proves the cluster is stopped; anything else keeps data and retries.
for (const [name, statusError] of [
  ['exit 4 (data directory inaccessible)', execError(4, 'pg_ctl: could not access directory')],
  [
    'spawn ENOENT',
    Object.assign(new Error('spawnSync pg_ctl ENOENT'), { code: 'ENOENT', status: null }),
  ],
  [
    'timeout',
    Object.assign(new Error('spawnSync pg_ctl ETIMEDOUT'), {
      code: 'ETIMEDOUT',
      status: null,
      signal: 'SIGTERM',
    }),
  ],
] as const) {
  test(`pg_ctl status ${name} after a failed stop keeps data and dbStarted for retry`, async () => {
    let failing = true;
    const stopError = execError(1, 'pg_ctl stop failed');
    const { os, log } = fakeOs(
      {},
      {
        exec: (c) => {
          if (!failing || c.file !== 'pg_ctl') return;
          if (c.args.includes('stop')) throw stopError;
          if (c.args.includes('status')) throw statusError;
        },
      },
    );
    const harness = createHarness(os);
    await harness.start();
    const err = await withinMs(harness.stop(), 1000).then(
      () => assert.fail('stop must not claim the cluster stopped'),
      (e: unknown) => e,
    );
    assert.ok(err instanceof AggregateError, `expected AggregateError, got ${err}`);
    assert.ok(err.errors.includes(stopError), 'stop error preserved');
    assert.ok(err.errors.includes(statusError), 'unexpected status error preserved');
    assert.match(err.message, /may still be running/);
    assert.deepEqual(log.rm, [], 'owned data kept while postgres may be running');
    assert.equal(harness.dbStarted, true, 'cluster stays owned for a retry');
    failing = false;
    const stops = log.events.filter((e) => e === 'pg_ctl:stop').length;
    await withinMs(harness.stop(), 1000);
    assert.equal(log.events.filter((e) => e === 'pg_ctl:stop').length, stops + 1, 'stop retried');
    assert.deepEqual(log.rm, [ROOT]);
  });
}

// --- Proxy stop is bounded and best effort -------------------------------------------------

async function stopFailure(harness: Harness): Promise<AggregateError> {
  const err = await withinMs(harness.stop(), 1000).then(
    () => assert.fail('stop should report the proxy failure'),
    (e: unknown) => e,
  );
  assert.ok(err instanceof AggregateError, `expected AggregateError, got ${err}`);
  return err;
}

/** Fake proxy whose `close` is replaced by `close(original, cb)` while `broken()` holds. */
function brokenClose(broken: () => boolean, close: (cb?: (e?: Error) => void) => void) {
  return (server: FakeServer) => {
    const original = server.close as (cb?: (e?: Error) => void) => void;
    server.close = (cb?: (e?: Error) => void) => (broken() ? close(cb) : original(cb));
  };
}

test('proxy close that throws synchronously still stops postgres and keeps the proxy for retry', async () => {
  let broken = true;
  const thrown = new Error('close exploded');
  const onProxy = brokenClose(
    () => broken,
    () => {
      throw thrown;
    },
  );
  const { os, log } = fakeOs({}, { onProxy });
  const harness = createHarness(os);
  await harness.start();
  const err = await stopFailure(harness);
  assert.ok(err.errors.includes(thrown), 'synchronous close error preserved');
  assert.match(err.message, /may still be listening/);
  assert.ok(log.events.includes('pg_ctl:stop'), 'owned postgres still stopped');
  assert.ok(harness.webServer, 'proxy handle retained while it may be listening');
  broken = false;
  await withinMs(harness.stop(), 1000);
  assert.ok(log.events.includes('close:40001'), 'later stop retries the close');
  assert.equal(harness.webServer, undefined);
});

test('proxy closeAllConnections that throws is reported and does not block postgres shutdown', async () => {
  const thrown = new Error('closeAllConnections exploded');
  const { os, log } = fakeOs(
    {},
    {
      onProxy: (server) =>
        (server.closeAllConnections = () => {
          throw thrown;
        }),
    },
  );
  const harness = createHarness(os);
  await harness.start();
  const err = await stopFailure(harness);
  assert.ok(err.errors.includes(thrown), 'closeAllConnections error preserved');
  assert.ok(log.events.includes('pg_ctl:stop'), 'owned postgres still stopped');
  assertCleanedUp(log);
  assert.equal(harness.webServer, undefined, 'listener closed by its callback');
});

test('proxy close callback error is reported, postgres is stopped and the proxy is retained', async () => {
  let broken = true;
  const failed = new Error('close callback failed');
  const onProxy = brokenClose(
    () => broken,
    (cb) => setImmediate(() => cb?.(failed)),
  );
  const { os, log } = fakeOs({}, { onProxy });
  const harness = createHarness(os);
  await harness.start();
  const err = await stopFailure(harness);
  assert.ok(err.errors.includes(failed), 'callback error preserved');
  assert.ok(log.events.includes('pg_ctl:stop'), 'owned postgres still stopped');
  assert.ok(harness.webServer, 'proxy handle retained while it may be listening');
  broken = false;
  await withinMs(harness.stop(), 1000);
  assert.equal(harness.webServer, undefined);
});

test('proxy close without a callback times out, postgres is stopped and stop can retry', async () => {
  let broken = true;
  const onProxy = brokenClose(
    () => broken,
    () => {},
  );
  const { os, log } = fakeOs({}, { onProxy });
  const harness = createHarness(os);
  await harness.start();
  const err = await stopFailure(harness);
  assert.match(err.message, /Timed out closing the static proxy/);
  assert.match(err.message, /may still be listening/);
  assert.ok(log.events.includes('pg_ctl:stop'), 'owned postgres still stopped');
  assert.ok(harness.webServer, 'proxy handle retained while it may be listening');
  broken = false;
  await withinMs(harness.stop(), 1000);
  assert.equal(harness.webServer, undefined);
});

test('start is refused while a retained proxy is still owned, even after the root is removed', async () => {
  let broken = true;
  const failed = new Error('close callback failed');
  const onProxy = brokenClose(
    () => broken,
    (cb) => setImmediate(() => cb?.(failed)),
  );
  const { os, log } = fakeOs({}, { onProxy });
  const harness = createHarness(os);
  await harness.start();
  const original = harness.webServer;
  const originalOrigin = harness.apiOrigin;
  const err = await stopFailure(harness);
  assert.ok(err.errors.includes(failed), 'callback error preserved');
  assert.equal(harness.webServer, original, 'proxy handle retained while it may be listening');
  // API and DB are stopped, so the root may already be gone; the proxy is still owned.
  const effects = {
    events: log.events.length,
    mkdtemp: log.mkdtemp.length,
    exec: log.exec.length,
    spawn: log.spawn.length,
  };
  await assert.rejects(withinMs(harness.start(), 1000), /still owns/);
  assert.deepEqual(
    {
      events: log.events.length,
      mkdtemp: log.mkdtemp.length,
      exec: log.exec.length,
      spawn: log.spawn.length,
    },
    effects,
    `refused start has no OS effects: ${log.events.slice(effects.events).join(' ')}`,
  );
  assert.equal(harness.webServer, original, 'retained proxy handle is not replaced');
  assert.equal(harness.apiOrigin, originalOrigin, 'retained proxy keeps its API origin');
  assert.equal(harness.apiProc, undefined, 'no API spawned by a refused start');
  broken = false;
  await withinMs(harness.stop(), 1000);
  assert.equal(log.events.at(-1), 'close:40001', 'retry closes the original proxy');
  assert.equal(harness.webServer, undefined);
  await withinMs(harness.start(), 1000);
  assert.notEqual(harness.webServer, original, 'fresh start owns a new proxy');
  await withinMs(harness.stop(), 1000);
  assert.equal(harness.webServer, undefined);
  assert.equal(harness.root, '');
});

test('a proxy that is known not to be listening counts as closed', async () => {
  const notRunning = Object.assign(new Error('Server is not running.'), {
    code: 'ERR_SERVER_NOT_RUNNING',
  });
  const onProxy = (server: FakeServer) => {
    server.listening = false;
    server.close = (cb?: (e?: Error) => void) => setImmediate(() => cb?.(notRunning));
  };
  const { os, log } = fakeOs({}, { onProxy });
  const harness = createHarness(os);
  await harness.start();
  await withinMs(harness.stop(), 1000);
  assert.equal(harness.webServer, undefined);
  assertCleanedUp(log);
});

test('repeated stop is a no-op once everything is torn down', async () => {
  const { os, log } = fakeOs();
  const harness = createHarness(os);
  await harness.start();
  await harness.stop();
  const before = log.events.length;
  await harness.stop();
  await harness.stop();
  assert.deepEqual(log.events.slice(before), []);
  assertCleanedUp(log);
});

test('stop before start does nothing', async () => {
  const { os, log } = fakeOs();
  await createHarness(os).stop();
  assert.deepEqual(log.events, []);
});

// --- Real isolated probe -----------------------------------------------------------------
// Uses the real cargo/initdb/pg_ctl/black-shores under the Nix shell's TMPDIR with a hostile
// inherited environment. Only touches the harness-owned scratch root and loopback ports.

function alive(pid: number) {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return (error as NodeJS.ErrnoException).code === 'EPERM';
  }
}

function tmpLeftovers() {
  return readdirSync('/tmp').filter((n) => n.startsWith('bs1-') || n.startsWith('bs-slice1-'));
}

function observedOs(extra: Partial<HarnessOs> = {}) {
  const seen = { root: '', apiPid: 0 };
  const os: HarnessOs = {
    ...nodeOs,
    env: { ...process.env, ...HOSTILE_ENV },
    mkdtempSync: ((prefix: string) => (seen.root = mkdtempSync(prefix))) as typeof mkdtempSync,
    spawn: ((...args: Parameters<typeof spawn>) => {
      const child = spawn(...args);
      seen.apiPid = child.pid ?? 0;
      return child;
    }) as typeof spawn,
    ...extra,
  };
  return { os, seen };
}

function postmasterPid(root: string) {
  return Number(readFileSync(join(root, 'pg', 'postmaster.pid'), 'utf8').split('\n')[0]);
}

test('real: isolated start serves the API and stop removes every owned resource', async () => {
  const before = tmpLeftovers();
  const { os, seen } = observedOs();
  const harness = new Harness(os);
  let postmaster = 0;
  try {
    await harness.start();
    assert.ok(seen.root.startsWith(`${process.env.TMPDIR}/bs1-`), seen.root);
    assert.ok(existsSync(join(seen.root, '.s.PGSQL.5432')), 'socket lives in the owned root');
    postmaster = postmasterPid(seen.root);
    assert.ok(alive(postmaster) && alive(seen.apiPid));
    const res = await fetch(`${harness.baseUrl}/api/ready`);
    assert.equal(await res.text(), 'ready');
    await harness.restartApi();
    assert.equal(await (await fetch(`${harness.baseUrl}/api/ready`)).text(), 'ready');
  } finally {
    await harness.stop();
  }
  assert.ok(!existsSync(seen.root), 'owned root removed');
  assert.ok(!alive(seen.apiPid), 'API child stopped');
  assert.ok(!alive(postmaster), 'postmaster stopped');
  assert.deepEqual(tmpLeftovers(), before, 'nothing created under /tmp');
});

test('real: proxy bind failure after DB and API start tears both down', async () => {
  const before = tmpLeftovers();
  const injected = Object.assign(new Error('injected EADDRINUSE'), { code: 'EADDRINUSE' });
  let postmaster = 0;
  let apiPidAtFailure = 0;
  const { os, seen } = observedOs({
    createServer: ((...args: Parameters<typeof createServer>) => {
      const server = createServer(...args);
      // DB and API are running by now: record them, then fail the bind.
      postmaster = postmasterPid(seen.root);
      apiPidAtFailure = seen.apiPid;
      server.listen = (() => {
        setImmediate(() => server.emit('error', injected));
        return server;
      }) as typeof server.listen;
      return server;
    }) as typeof createServer,
  });
  const harness = new Harness(os);
  await assert.rejects(harness.start(), (err) => err === injected);
  assert.ok(postmaster > 0 && apiPidAtFailure > 0, 'failure injected after DB and API start');
  assert.ok(!alive(apiPidAtFailure), 'API child stopped');
  assert.ok(!alive(postmaster), 'postmaster stopped');
  assert.ok(!existsSync(seen.root), 'owned root removed');
  assert.equal(harness.root, '');
  await harness.stop();
  assert.deepEqual(tmpLeftovers(), before, 'nothing created under /tmp');
});

/** Resolves true if something accepts a TCP connection on the loopback port. */
function accepts(port: number) {
  return new Promise<boolean>((done) => {
    const socket = connect(port, '127.0.0.1');
    socket.setTimeout(1000, () => (socket.destroy(), done(true)));
    socket.once('connect', () => (socket.destroy(), done(true)));
    socket.once('error', () => done(false));
  });
}

test('real: proxy that binds and then fails is closed along with DB and API', async () => {
  const before = tmpLeftovers();
  const injected = new Error('injected failure after proxy bind');
  let proxy: Server | undefined;
  let proxyPort = 0;
  let postmaster = 0;
  let apiPidAtFailure = 0;
  const { os, seen } = observedOs({
    createServer: ((...args: Parameters<typeof createServer>) => {
      const server = createServer(...args);
      proxy = server;
      postmaster = postmasterPid(seen.root);
      apiPidAtFailure = seen.apiPid;
      const listen = server.listen.bind(server) as (
        port: number,
        host: string,
        cb: () => void,
      ) => Server;
      // Really bind, then fail instead of completing.
      server.listen = ((port: number, host: string) =>
        listen(port, host, () => {
          proxyPort = (server.address() as AddressInfo).port;
          server.emit('error', injected);
        })) as typeof server.listen;
      return server;
    }) as typeof createServer,
  });
  const harness = new Harness(os);
  try {
    await assert.rejects(harness.start(), (err) => err === injected);
    assert.ok(proxyPort > 0 && postmaster > 0 && apiPidAtFailure > 0, 'proxy really bound');
    assert.equal(await accepts(proxyPort), false, 'proxy port no longer accepts connections');
    assert.equal(harness.webServer, undefined);
    assert.ok(!alive(apiPidAtFailure), 'API child stopped');
    assert.ok(!alive(postmaster), 'postmaster stopped');
    assert.ok(!existsSync(seen.root), 'owned root removed');
  } finally {
    // Keep a failing run from leaking the listener into later tests.
    if (proxy?.listening) proxy.close();
    await harness.stop();
  }
  assert.deepEqual(tmpLeftovers(), before, 'nothing created under /tmp');
});
