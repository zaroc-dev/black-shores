import { test, expect, type Page } from '@playwright/test';
import { spawn, execFileSync, type ChildProcess } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs';
import { createServer, type Server } from 'node:http';
import { createServer as createNetServer } from 'node:net';
import { extname, join, resolve } from 'node:path';

const repoRoot = resolve('../..');
const buildDir = resolve('build');
// Assigned per run so the test never reaches a `tools/dev` server on the default port.
let apiOrigin = '';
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

const btn = (page: Page, name: string | RegExp) =>
  page.getByRole('button', { name, exact: typeof name === 'string' });

const openNav = async (page: Page, name: string) => {
  const navBtn = btn(page, 'Open navigation');
  if (await navBtn.isVisible()) await navBtn.click();
  await page.locator('nav').getByRole('button', { name, exact: true }).click();
};

function startWebProxy(): Promise<{ server: Server; url: string }> {
  return new Promise((resolveServer, reject) => {
    const server = createServer(async (req, res) => {
      try {
        const reqUrl = new URL(req.url || '/', 'http://127.0.0.1');
        if (reqUrl.pathname.startsWith('/api/')) {
          const chunks: Buffer[] = [];
          for await (const chunk of req) chunks.push(Buffer.from(chunk));
          const body = chunks.length ? Buffer.concat(chunks) : undefined;
          const upstream = await fetch(apiOrigin + reqUrl.pathname + reqUrl.search, {
            method: req.method,
            headers: {
              ...(req.headers['content-type']
                ? { 'content-type': String(req.headers['content-type']) }
                : {}),
              ...(req.headers.accept ? { accept: String(req.headers.accept) } : {}),
            },
            body: req.method && ['GET', 'HEAD'].includes(req.method) ? undefined : body,
          });
          const headers: Record<string, string> = {};
          upstream.headers.forEach((value, key) => {
            if (key.toLowerCase() !== 'transfer-encoding') headers[key] = value;
          });
          res.writeHead(upstream.status, headers);
          const buf = Buffer.from(await upstream.arrayBuffer());
          res.end(buf);
          return;
        }

        const rel = reqUrl.pathname === '/' ? 'index.html' : reqUrl.pathname.replace(/^\/+/, '');
        let filePath = resolve(buildDir, rel);
        if (
          !filePath.startsWith(buildDir) ||
          !existsSync(filePath) ||
          statSync(filePath).isDirectory()
        ) {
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
    server.on('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      if (!addr || typeof addr === 'string') return reject(new Error('Failed to bind proxy port'));
      resolveServer({ server, url: `http://127.0.0.1:${addr.port}` });
    });
  });
}

function freePort(): Promise<number> {
  return new Promise((resolvePort, reject) => {
    const probe = createNetServer();
    probe.once('error', reject);
    probe.listen(0, '127.0.0.1', () => {
      const addr = probe.address();
      const port = addr && typeof addr !== 'string' ? addr.port : 0;
      probe.close(() => (port ? resolvePort(port) : reject(new Error('No free port'))));
    });
  });
}

async function waitForReady(timeoutMs = 15000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    try {
      const res = await fetch(`${apiOrigin}/api/ready`);
      if (res.ok && (await res.text()) === 'ready') return;
    } catch {
      // Server still booting
    }
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error('Timed out waiting for /api/ready');
}

async function stopChild(proc: ChildProcess | undefined) {
  if (!proc || proc.exitCode !== null) return;
  await new Promise<void>((done) => {
    const timer = setTimeout(() => {
      proc.kill('SIGKILL');
    }, 3000);
    proc.once('exit', () => {
      clearTimeout(timer);
      done();
    });
    proc.kill('SIGINT');
  });
}

class Harness {
  socketDir = '';
  pgData = '';
  apiProc: ChildProcess | undefined;
  webServer: Server | undefined;
  baseUrl = '';

  async start() {
    // Always rebuild: an existing binary may predate the current sources.
    execFileSync('cargo', ['build', '--locked'], { cwd: repoRoot, stdio: 'inherit' });
    apiOrigin = `http://127.0.0.1:${await freePort()}`;
    this.socketDir = mkdtempSync('/tmp/bs-slice1-');
    this.pgData = join(this.socketDir, 'data');
    execFileSync(
      'initdb',
      ['-U', 'shores', '-A', 'trust', '--locale=C', '--encoding=UTF8', '-D', this.pgData],
      {
        stdio: 'ignore',
      },
    );
    execFileSync(
      'pg_ctl',
      [
        '-D',
        this.pgData,
        '-l',
        join(this.socketDir, 'postgres.log'),
        '-o',
        `-c listen_addresses='' -p 5432 -k '${this.socketDir}'`,
        '-w',
        'start',
      ],
      { stdio: 'ignore' },
    );
    await this.startApi();
    const proxy = await startWebProxy();
    this.webServer = proxy.server;
    this.baseUrl = proxy.url;
  }

  async startApi() {
    const env: NodeJS.ProcessEnv = {
      ...process.env,
      BS_SOCKET: this.socketDir,
      BS_ADDR: apiOrigin.slice('http://'.length),
      // Explicitly disable all external provider connections
      HTTP_PROXY: 'http://127.0.0.1:1',
      HTTPS_PROXY: 'http://127.0.0.1:1',
      ALL_PROXY: 'http://127.0.0.1:1',
      NO_PROXY: '127.0.0.1,localhost',
    };
    const proc = spawn(serverBin, [], { cwd: repoRoot, env, stdio: 'pipe' });
    this.apiProc = proc;
    let stderr = '';
    let stdout = '';
    const bound = new Promise<void>((resolve) => {
      proc.stdout?.on('data', (chunk) => {
        stdout += String(chunk);
        if (stdout.includes('Black Shores API on')) resolve();
      });
    });
    proc.stderr?.on('data', (chunk) => {
      stderr += String(chunk);
    });
    const exited = new Promise<never>((_, reject) => {
      proc.once('exit', (code, signal) => {
        reject(
          new Error(
            `black-shores exited before ready (code=${code}, signal=${signal}): ${stderr.trim()}`,
          ),
        );
      });
    });
    await Promise.race([bound, exited]);
    await Promise.race([waitForReady(), exited]);
  }

  async restartApi() {
    await stopChild(this.apiProc);
    this.apiProc = undefined;
    await this.startApi();
  }

  async stop() {
    await stopChild(this.apiProc);
    this.apiProc = undefined;
    if (this.webServer) {
      await new Promise<void>((done) => this.webServer!.close(() => done()));
      this.webServer = undefined;
    }
    if (this.pgData && existsSync(this.pgData)) {
      try {
        execFileSync('pg_ctl', ['-D', this.pgData, '-m', 'fast', '-w', 'stop'], { stdio: 'ignore' });
      } catch {
        // Ignore if already stopped
      }
    }
    if (this.socketDir && existsSync(this.socketDir)) {
      rmSync(this.socketDir, { recursive: true, force: true });
    }
  }
}

test.describe.serial('slice 1 exit test against real local API', () => {
  const harness = new Harness();
  const externalUrls: string[] = [];

  test.beforeAll(async () => {
    await harness.start();
  });

  test.afterAll(async () => {
    await harness.stop();
  });

  test.beforeEach(async ({ page }) => {
    externalUrls.length = 0;
    page.on('pageerror', (err) => {
      throw err;
    });
    // Guarantee zero external requests from the browser (all provider connections disabled).
    await page.context().route('**/*', async (route) => {
      const url = new URL(route.request().url());
      if (url.origin !== harness.baseUrl) {
        externalUrls.push(url.href);
        await route.abort('blockedbyclient');
        return;
      }
      await route.continue();
    });
  });

  test('H1-H4 Home fixtures, B1 inline subissues + child-only filter, and narrow width', async ({
    page,
  }) => {
    await page.goto(harness.baseUrl);
    await expect(page.getByRole('heading', { name: /Good .*Zaroc/ })).toBeVisible();
    await expect(page.getByText('Local API · PostgreSQL ready')).toBeVisible();
    // Coordinator offline per fixture, manual navigation remains usable.
    await expect(page.getByLabel('Message Shorekeeper')).toBeDisabled();
    await expect(btn(page, /Dashboard/)).toBeVisible();
    await expect(btn(page, /Shopping report/)).toBeVisible();
    await expect(btn(page, /Review layout/)).toBeVisible();

    // B1: Open Atlas board and verify mixed-status parent inline expansion & child-only filtering.
    await openNav(page, 'Atlas');
    const toggle = btn(page, /1\/2 subissues/);
    await expect(toggle).toHaveAttribute('aria-expanded', 'false');
    await toggle.press('Enter');
    await expect(toggle).toHaveAttribute('aria-expanded', 'true');
    const doneChild = page.locator('button.child', { hasText: 'Done' });
    const blockedChild = page.locator('button.child', { hasText: 'Blocked' });
    await expect(doneChild).toBeVisible();
    await expect(blockedChild).toBeVisible();

    // Open blocked child directly without opening parent; closing restores expansion.
    await blockedChild.click();
    await expect(page.getByRole('dialog')).toContainText('Blocked');
    await page.keyboard.press('Escape');
    await expect(toggle).toHaveAttribute('aria-expanded', 'true');

    // Collapse parent, then filter by Blocked (child-only match): parent stays for context, child reveals.
    await toggle.click();
    await expect(toggle).toHaveAttribute('aria-expanded', 'false');
    await btn(page, 'Filters').click();
    await page.getByLabel('Status').selectOption('Blocked');
    await expect(toggle).toContainText('1 matched');
    await expect(blockedChild).toHaveCount(1);
    await expect(doneChild).toHaveCount(0);

    // Clear filter restores prior collapsed state.
    await btn(page, 'Clear').click();
    await expect(toggle).toHaveAttribute('aria-expanded', 'false');

    // Narrow-width reading stays usable without horizontal overflow.
    await page.setViewportSize({ width: 390, height: 844 });
    await openNav(page, 'Home');
    expect(await page.evaluate(() => document.body.scrollWidth)).toBeLessThanOrEqual(390);
    await openNav(page, 'Artifacts');
    expect(await page.locator('main').evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    expect(externalUrls).toEqual([]);
  });

  test('B2 create, prioritize, assign fake profile, and see progress after browser refresh', async ({
    page,
  }) => {
    await page.goto(harness.baseUrl);
    await openNav(page, 'Atlas');

    await btn(page, 'New issue').click();
    await page.getByLabel('Title').fill('Audit layout spacing');
    await page.getByLabel('Priority').selectOption('High');
    await btn(page, 'Create issue').click();

    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Audit layout spacing');
    await expect(dialog).toContainText('Backlog');

    // Change priority via API and authorize to Todo.
    await dialog.getByLabel('Priority').selectOption('Urgent');
    await btn(page, 'Authorize and queue').click();
    await expect(dialog).toContainText('Todo');

    // Reload to verify persisted priority and Todo state.
    await page.reload();
    await expect(btn(page, /Audit layout spacing/)).toBeVisible();
    await expect(page.getByRole('region', { name: 'Todo' })).toContainText('Audit layout spacing');
    await expect(btn(page, /Audit layout spacing/)).toContainText('Urgent');

    // Assign fake profile to start fixture run, then immediately refresh the browser.
    await btn(page, /Audit layout spacing/).click();
    await btn(page, /Assign Demo specialist and start run/).click();
    await expect(dialog).toContainText('In progress');

    await page.reload();
    const runningCard = btn(page, /Audit layout spacing/);
    await expect(runningCard).toBeVisible();
    await expect(runningCard).toHaveAttribute('draggable', 'false');
    // Progress is visible after browser refresh, and finishes into In review automatically.
    await expect(runningCard).toContainText(/Building fixture|%/);
    await expect(page.getByRole('region', { name: 'In review' })).toContainText('Audit layout spacing', {
      timeout: 10000,
    });
    expect(externalUrls).toEqual([]);
  });

  test('minimal fixture: preview v1, feedback, restart server, compare v2 vs v1, accept, complete, and Markdown report feed', async ({
    page,
  }) => {
    await page.goto(harness.baseUrl);
    await expect(page.getByText('Local API · PostgreSQL ready')).toBeVisible();

    // Preview Dashboard v1 from the WEB-1 board card.
    await openNav(page, 'Atlas');
    await btn(page, /WEB-1 /).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('WEB-1');
    await expect(dialog).toContainText('In review');
    const v1Frame = dialog.locator('iframe.html-frame').first();
    await expect(v1Frame).toBeVisible();
    const v1Src = await v1Frame.getAttribute('src');
    expect(v1Src).toMatch(/^\/api\/revisions\/.+\/files\/index\.html$/);
    const v1Html = await page.evaluate(async (u) => (await fetch(u!)).text(), v1Src);
    expect(v1Html).toContain('240px');

    // Request a narrower sidebar on v1.
    await btn(page, 'Request changes').click();
    await page.getByLabel('Revision feedback').fill('Narrow the sidebar');
    await btn(page, 'Send feedback').click();
    await expect(dialog).toContainText('In progress');

    // Restart the real Axum server between feedback and review without resetting PostgreSQL!
    await harness.restartApi();

    // Reload browser after server restart and wait for follow-up v2 to reach In review.
    await page.reload();
    await openNav(page, 'Atlas');
    await expect(page.getByRole('region', { name: 'In review' })).toContainText('WEB-1', {
      timeout: 12000,
    });

    // Open WEB-1, verify v2 narrow sidebar, compare v2 with v1 while preserving original feedback.
    await btn(page, /WEB-1 /).click();
    await expect(dialog).toContainText('v2');
    const v2Src = await dialog.locator('iframe.html-frame').first().getAttribute('src');
    expect(v2Src).not.toEqual(v1Src);
    const v2Html = await page.evaluate(async (u) => (await fetch(u!)).text(), v2Src);
    expect(v2Html).toContain('132px');

    await btn(page, 'Compare').click();
    await expect(dialog.locator('iframe.html-frame')).toHaveCount(2);
    await expect(dialog).toContainText('Narrow the sidebar');

    // Accept v2: issue MUST remain In review; completion is a separate explicit action.
    await btn(page, 'Accept revision').click();
    await expect(dialog).toContainText('Accepted v2');
    await expect(dialog).toContainText('In review');
    await expect(btn(page, 'Complete issue')).toBeVisible();

    // Complete WEB-1 explicitly.
    await btn(page, 'Complete issue').click();
    await expect(page.getByRole('region', { name: 'Done' })).toContainText('WEB-1');

    // Global feed contains both the app (with v1+v2 history) and the Markdown report (no Git metadata).
    await openNav(page, 'Artifacts');
    await expect(btn(page, /Dashboard.*WEB-1/)).toBeVisible();
    await expect(btn(page, /Shopping report.*SHOP-1/)).toBeVisible();

    await page.getByLabel('Show all revisions').check();
    await expect(btn(page, /Dashboard · v2.*WEB-1/)).toBeVisible();
    await expect(btn(page, /Dashboard · v1.*WEB-1/)).toBeVisible();

    // Verify v1 still preserves original feedback and cannot be accepted.
    await btn(page, /Dashboard · v1.*WEB-1/).click();
    await expect(dialog).toContainText('Narrow the sidebar');
    await expect(btn(page, 'Accept revision')).toHaveCount(0);
    await page.keyboard.press('Escape');

    // Open Shopping report (Markdown, no Git metadata), accept and complete explicitly.
    await btn(page, /Shopping report/).click();
    await expect(dialog).toContainText('SHOP-1');
    await expect(dialog).toContainText('Fixture basket of apples, rice and tea.');
    await expect(dialog).toContainText('Market B — €14');
    // No code/Git Changes tab on Markdown report.
    await expect(dialog.getByRole('button', { name: 'Changes', exact: true })).toHaveCount(0);
    await btn(page, 'Accept revision').click();
    await expect(dialog).toContainText('In review');
    await btn(page, 'Complete issue').click();

    // Neither acceptance nor completion made any external call.
    expect(externalUrls).toEqual([]);
  });

  test('stale tab gets 409 conflict and refreshes; duplicate submit is disabled and API replays idempotently', async ({
    page,
    context,
  }) => {
    await page.goto(harness.baseUrl);
    await openNav(page, 'Atlas');

    // Test UI double-submit protection by delaying issue creation slightly and clicking twice.
    let createPosts = 0;
    await page.route('**/api/projects/WEB/issues', async (route) => {
      if (route.request().method() === 'POST') {
        createPosts += 1;
        await new Promise((r) => setTimeout(r, 250));
      }
      await route.continue();
    });

    await btn(page, 'New issue').click();
    await page.getByLabel('Title').fill('Check stale conflict');
    const createBtn = btn(page, 'Create issue');
    await createBtn.click();
    await expect(createBtn).toBeDisabled();
    await createBtn.click({ force: true, timeout: 300 }).catch(() => {});
    await expect(page.getByRole('dialog')).toContainText('Check stale conflict');
    expect(createPosts).toBe(1);
    await page.unroute('**/api/projects/WEB/issues');

    // Start run on the new issue and wait until it enters In review.
    await btn(page, /Assign Demo specialist and start/).click();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('region', { name: 'In review' })).toContainText('Check stale conflict', {
      timeout: 12000,
    });

    // Open a second tab on the SAME issue at the same version before mutating.
    const tabB = await context.newPage();
    await tabB.goto(page.url());
    await expect(btn(tabB, /Check stale conflict/)).toBeVisible();

    await btn(page, /Check stale conflict/).click();
    await btn(tabB, /Check stale conflict/).click();

    // Tab A accepts v1 -> succeeds and bumps version on server.
    await btn(page, 'Accept revision').click();
    await expect(page.getByRole('dialog')).toContainText('Accepted v1');

    // Tab B is now stale: clicking Accept revision gets HTTP 409 stale_version,
    // refreshes Tab B to latest state, and displays a clear conflict alert.
    await btn(tabB, 'Accept revision').click();
    await expect(tabB.getByRole('alert')).toContainText(/changed elsewhere|Refreshed/i);
    await expect(tabB.getByRole('dialog')).toContainText('Accepted v1');
    await expect(btn(tabB, 'Complete issue')).toBeVisible();
    await tabB.close();

    // Verify API-level duplicate submission with identical idempotencyKey replays 200 without duplicating,
    // and conflicting payload with same key returns 409 idempotency_conflict.
    const boardRes = await fetch(`${harness.baseUrl}/api/projects/WEB/board`);
    const board = (await boardRes.json()) as {
      issues: { id: string; title: string; version: number }[];
    };
    const target = board.issues.find((i) => i.title === 'Check stale conflict')!;
    const idemKey = `dup-test-${Date.now()}`;
    const body = JSON.stringify({
      idempotencyKey: idemKey,
      expectedVersion: target.version,
      priority: 'urgent',
    });
    const first = await fetch(`${harness.baseUrl}/api/issues/${target.id}/priority`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body,
    });
    expect(first.status).toBe(200);
    const firstJson = (await first.json()) as { issue: { version: number; priority: string } };
    expect(firstJson.issue.priority).toBe('urgent');

    const replay = await fetch(`${harness.baseUrl}/api/issues/${target.id}/priority`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body,
    });
    expect(replay.status).toBe(200);
    const replayJson = (await replay.json()) as { issue: { version: number } };
    expect(replayJson.issue.version).toBe(firstJson.issue.version);

    const conflict = await fetch(`${harness.baseUrl}/api/issues/${target.id}/priority`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({
        idempotencyKey: idemKey,
        expectedVersion: target.version,
        priority: 'low',
      }),
    });
    expect(conflict.status).toBe(409);
    const conflictJson = (await conflict.json()) as { error: string };
    expect(conflictJson.error).toBe('idempotency_conflict');
    expect(externalUrls).toEqual([]);
  });
});
