import { test, expect } from '@playwright/test';
// PC-05: Per-project permissions, persistent exact-target Inbox decisions, durable event history,
// and authenticated MCP bridge against the real API.
import { Harness } from './slice1-harness.ts';

test.describe.serial('Permissions, event history and inbox (PC-05)', () => {
  const harness = new Harness();
  harness.apiEnv = { BS_COORDINATOR: 'fake' };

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

  test('edit project permissions, resolve and revoke exact-target inbox decision, and replay event history across restart', async ({
    page,
  }) => {
    // 1. Open WEB project Settings and update the per-project authority matrix.
    await page.goto(`${harness.baseUrl}/#Project/WEB`);
    await page.getByRole('button', { name: 'Settings', exact: true }).click();
    await expect(page.getByRole('heading', { name: 'Project permissions' })).toBeVisible();
    await expect(page.getByText('Policy v1')).toBeVisible();

    await page.getByLabel('Git push').selectOption('allow');
    await page.getByRole('button', { name: 'Save permissions' }).click();
    await expect(page.getByText('Policy v2')).toBeVisible();

    // Reload to confirm the new immutable policy version persists.
    await page.reload();
    await page.getByRole('button', { name: 'Settings', exact: true }).click();
    await expect(page.getByText('Policy v2')).toBeVisible();
    await expect(page.getByLabel('Git push')).toHaveValue('allow');
    await expect(page.getByLabel('Create pull request')).toHaveValue('ask');

    // 2. Bind an active coordinator generation and request a gated action (create_pr = ask).
    const csrfHeaders = { 'X-Requested-With': 'black-shores' };
    const handoverRes = await page.request.post(`${harness.baseUrl}/api/coordinator/handover`, {
      headers: csrfHeaders,
      data: {
        idempotencyKey: 'pc05-e2e-handover-1',
        expectedVersion: 0,
        name: 'Shorekeeper',
        label: 'e2e-gen-1',
      },
    });
    expect(handoverRes.ok()).toBeTruthy();
    const { token: coordToken } = (await handoverRes.json()) as { token: string };

    const boardRes = await page.request.get(`${harness.baseUrl}/api/projects/WEB/board`);
    expect(boardRes.ok()).toBeTruthy();
    const boardJson = (await boardRes.json()) as {
      issues: Array<{ id: string; key: string; scopeId: string }>;
    };
    const web1 = boardJson.issues.find((i) => i.key === 'WEB-1')!;
    expect(web1).toBeTruthy();

    const targetDigest = 'sha256:pc05-pr-digest-v1';
    const reqRes = await page.request.post(`${harness.baseUrl}/api/actions/request`, {
      headers: { ...csrfHeaders, Authorization: `Bearer ${coordToken}` },
      data: {
        idempotencyKey: 'pc05-e2e-req-pr-1',
        projectKey: 'WEB',
        issueId: web1.id,
        scopeId: web1.scopeId,
        action: 'create_pr',
        targetDigest,
        targetSummary: 'Open PR for WEB-1 dashboard refactor',
        consequence: 'Creates a pull request on origin for the verified diff.',
      },
    });
    expect(reqRes.ok()).toBeTruthy();
    const reqJson = (await reqRes.json()) as {
      outcome: string;
      policyVersion: number;
      decision: { id: string; version: number };
    };
    expect(reqJson.outcome).toBe('pending');
    expect(reqJson.policyVersion).toBe(2);
    const decisionId = reqJson.decision.id;

    // 3. Reload the UI so Inbox picks up the persistent pending decision, then approve from Web.
    await page.reload();
    const inboxBtn = page.getByRole('button', { name: 'Inbox, 1 pending' });
    await expect(inboxBtn).toBeVisible();
    await inboxBtn.click();
    const dialog = page.getByRole('dialog');
    await expect(dialog.getByText('Open PR for WEB-1 dashboard refactor')).toBeVisible();
    await dialog.getByText('Open PR for WEB-1 dashboard refactor').click();

    await expect(dialog.getByText(targetDigest)).toBeVisible();
    await expect(dialog.getByText('create_pr')).toBeVisible();
    await expect(dialog.getByText(/Policy v2/)).toBeVisible();
    await dialog.getByRole('button', { name: 'Approve', exact: true }).click();
    await expect(dialog.getByText('Approved via web')).toBeVisible();

    // 4. Duplicate cross-surface resolve (e.g. Discord) fails with 409 already_resolved.
    const dupRes = await page.request.post(`${harness.baseUrl}/api/decisions/${decisionId}/resolve`, {
      headers: csrfHeaders,
      data: {
        idempotencyKey: 'pc05-e2e-dup-discord',
        expectedVersion: 1,
        choice: 'approve',
        targetDigest,
        surface: 'discord',
        note: 'Late Discord click',
      },
    });
    expect(dupRes.status()).toBe(409);
    const dupJson = (await dupRes.json()) as { error: string; resolvedSurface: string };
    expect(dupJson.error).toBe('already_resolved');
    expect(dupJson.resolvedSurface).toBe('web');

    // 5. Revoke approval from Web Inbox and verify execution is denied with 403 decision_revoked.
    await dialog.getByRole('button', { name: 'Revoke approval', exact: true }).click();
    await expect(dialog.getByText(/^Revoked/)).toBeVisible();

    const execRes = await page.request.post(`${harness.baseUrl}/api/actions/execute`, {
      headers: { ...csrfHeaders, Authorization: `Bearer ${coordToken}` },
      data: {
        idempotencyKey: 'pc05-e2e-exec-revoked',
        projectKey: 'WEB',
        issueId: web1.id,
        scopeId: web1.scopeId,
        action: 'create_pr',
        targetDigest,
        decisionId,
      },
    });
    expect(execRes.status()).toBe(403);
    const execJson = (await execRes.json()) as { error: string };
    expect(execJson.error).toBe('decision_revoked');

    // Close Inbox dialog.
    await page.keyboard.press('Escape');

    // 6. Inspect durable Event History in Activity tab and verify persistence across API restart.
    await page.goto(`${harness.baseUrl}/#Project/WEB`);
    await page.getByRole('button', { name: 'Activity', exact: true }).click();
    await expect(page.getByText('project.policy_updated').first()).toBeVisible();
    await expect(page.getByText('decision.created').first()).toBeVisible();
    await expect(page.getByText('decision.resolved').first()).toBeVisible();
    await expect(page.getByText('decision.revoked').first()).toBeVisible();

    // Verify authenticated MCP bridge exposes tools over JSON-RPC 2.0.
    const mcpRes = await page.request.post(`${harness.baseUrl}/api/mcp`, {
      headers: { ...csrfHeaders, Authorization: `Bearer ${coordToken}` },
      data: { jsonrpc: '2.0', id: 1, method: 'tools/list', params: {} },
    });
    expect(mcpRes.ok()).toBeTruthy();
    const mcpJson = (await mcpRes.json()) as {
      result: { tools: Array<{ name: string }> };
    };
    expect(mcpJson.result.tools.map((t) => t.name)).toContain('coordinator.snapshot');
    expect(mcpJson.result.tools.map((t) => t.name)).toContain('action.request');

    // Restart API and confirm policy version and durable events survive.
    await harness.restartApi();
    await page.reload();
    await page.goto(`${harness.baseUrl}/#Project/WEB`);
    await page.getByRole('button', { name: 'Activity', exact: true }).click();
    await expect(page.getByText('project.policy_updated').first()).toBeVisible();
    await expect(page.getByText('decision.revoked').first()).toBeVisible();
    await page.getByRole('button', { name: 'Settings', exact: true }).click();
    await expect(page.getByText('Policy v2')).toBeVisible();
  });
});
