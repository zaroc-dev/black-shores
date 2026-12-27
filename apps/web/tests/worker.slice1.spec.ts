import { test, expect, type APIRequestContext } from '@playwright/test';
// PC-07: a leased worker (deterministic fake adapter) runs a manual assignment while the
// browser is closed and the API restarts; the review panel explains waiting and stops runs.
import { Harness } from './slice1-harness.ts';

test.describe.serial('Leased worker execution (PC-07)', () => {
  const harness = new Harness();
  harness.apiEnv = { BS_COORDINATOR: 'fake' };
  const owner = { 'X-Requested-With': 'black-shores' };

  test.beforeAll(async () => {
    await harness.start();
  });

  test.afterAll(async () => {
    await harness.stop();
  });

  test.beforeEach(async ({ page }) => {
    page.on('pageerror', (err) => {
      throw err;
    });
    await page.context().route('**/*', async (route) => {
      const url = new URL(route.request().url());
      if (url.origin !== harness.baseUrl) return route.abort('blockedbyclient');
      return route.continue();
    });
  });

  async function post(
    request: APIRequestContext,
    path: string,
    data: unknown,
    token?: string,
  ): Promise<Record<string, any>> {
    const res = await request.post(`${harness.baseUrl}/api/${path}`, {
      headers: token ? { Authorization: `Bearer ${token}` } : owner,
      data,
    });
    expect(res.ok(), `${path}: ${await res.text()}`).toBeTruthy();
    return res.json();
  }

  async function get(request: APIRequestContext, path: string): Promise<Record<string, any>> {
    const res = await request.get(`${harness.baseUrl}/api/${path}`);
    expect(res.ok()).toBeTruthy();
    return res.json();
  }

  test('queue with a reason, lease to a fake worker, stop, retry and review after restart', async ({
    page,
  }) => {
    const { request } = page;
    const ho = await post(request, 'coordinator/handover', {
      idempotencyKey: 'pc07-ho',
      expectedVersion: 0,
      name: 'Shorekeeper',
    });
    const agent = await post(
      request,
      'agents',
      {
        idempotencyKey: 'pc07-agent',
        expectedVersion: 0,
        name: 'Basket Reporter',
        role: 'Report writer',
        runtime: 'fake',
        environment: 'scratch',
      },
      ho.token,
    );
    const project = await get(request, 'projects/SHOP');
    const created = await post(request, 'projects/SHOP/issues', {
      idempotencyKey: 'pc07-issue',
      expectedVersion: project.version,
      title: 'Weekly basket',
    });
    const issue = created.issue;
    await post(request, `issues/${issue.id}/assign`, {
      idempotencyKey: 'pc07-assign',
      expectedVersion: issue.version,
      profileId: agent.agent.id,
      scopeId: issue.scopeId,
    });

    // No worker yet: the card stays in Todo and the panel explains why.
    await page.goto(`${harness.baseUrl}/#Project/SHOP`);
    await page
      .getByRole('button', { name: /Weekly basket/ })
      .first()
      .click();
    await expect(page.getByTestId('run-waiting')).toContainText(
      'no registered worker offers this runtime and environment',
    );

    // The worker authenticates with its own token and claims the run while the browser is closed.
    const worker = await post(request, 'workers', {
      idempotencyKey: 'pc07-worker',
      name: 'fixture-host',
      adapterOrigin: 'fake',
      runtimes: ['fake'],
      environments: ['scratch'],
      capacity: 1,
      hostKind: 'always_on',
      inference: 'local',
      billing: 'none',
    });
    await page.goto('about:blank');
    const first = await post(request, 'worker/claim', { idempotencyKey: 'pc07-c1' }, worker.token);
    expect(first.lease.adapterOrigin).toBe('fake');

    await page.goto(`${harness.baseUrl}/#Project/SHOP`);
    await page
      .getByRole('button', { name: /Weekly basket/ })
      .first()
      .click();
    await expect(page.getByTestId('run-status')).toContainText('deterministic fake adapter');
    await page.getByRole('button', { name: 'Stop run' }).click();
    await expect(page.getByText('Run stopped.')).toBeVisible();

    // The stopped worker is fenced; the owner retries from the same pinned manifest.
    const fenced = await request.post(
      `${harness.baseUrl}/api/worker/runs/${first.lease.runId}/heartbeat`,
      { headers: { Authorization: `Bearer ${worker.token}` }, data: { epoch: first.lease.epoch } },
    );
    expect(fenced.status()).toBe(409);
    await page.getByRole('button', { name: 'Retry run (attempt 2)' }).click();
    await expect(page.getByTestId('run-waiting')).toContainText('attempt 2');

    // The worker leases attempt 2, uploads, then the API restarts before completion.
    await page.goto('about:blank');
    const second = await post(request, 'worker/claim', { idempotencyKey: 'pc07-c2' }, worker.token);
    const run = second.lease.runId;
    const epoch = second.lease.epoch;
    await post(
      request,
      `worker/runs/${run}/outputs`,
      { epoch, name: 'report.md', mediaType: 'text/markdown', content: '# Basket\n\nMarket B first.\n' },
      worker.token,
    );
    await harness.restartApi();
    await post(request, `worker/runs/${run}/complete`, { epoch, exitCode: 0 }, worker.token);

    // A successful exit only submits a revision; the owner still decides.
    await page.goto(`${harness.baseUrl}/#Project/SHOP`);
    await page
      .getByRole('button', { name: /Weekly basket/ })
      .first()
      .click();
    await expect(page.getByRole('button', { name: 'Accept revision' })).toBeVisible();
    const after = await get(request, `issues/${issue.id}`);
    expect(after.status).toBe('in_review');
  });
});
