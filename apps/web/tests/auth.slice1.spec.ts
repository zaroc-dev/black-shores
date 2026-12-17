import { test, expect } from '@playwright/test';
// A deployment-shaped server: authentication required and no demonstration data.
import { Harness } from './slice1-harness.ts';

const PASSWORD = 'a long owner passphrase';

test.describe.serial('owner sign-in on an installation without fixtures', () => {
  const harness = new Harness();
  harness.apiEnv = { BS_AUTH_MODE: 'required', BS_FIXTURES: 'off' };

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

  test('first setup, persistent session, sign-out and sign-in', async ({ page }) => {
    // Private data is unavailable before sign-in.
    const anonymous = await page.request.get(`${harness.baseUrl}/api/projects`);
    expect(anonymous.status()).toBe(401);

    await page.goto(harness.baseUrl);
    await expect(page.getByRole('heading', { name: 'Set up the owner account' })).toBeVisible();

    // The first visitor claims the installation; no operator command is needed.
    await page.getByLabel('Your name').fill('Ada');
    await page.getByLabel('New password').fill(PASSWORD);
    await page.getByLabel('Confirm password').fill('a different passphrase');
    await page.getByRole('button', { name: 'Create account' }).click();
    await expect(page.getByRole('alert')).toBeVisible();
    await page.getByLabel('Confirm password').fill(PASSWORD);
    await page.getByRole('button', { name: 'Create account' }).click();

    // A fresh installation is empty: no example projects, agents or conversations.
    await expect(page.getByRole('heading', { name: 'Set up the owner account' })).toBeHidden();
    await page.goto(`${harness.baseUrl}/#Projects`);
    await expect(page.getByRole('heading', { name: 'Projects', exact: true })).toBeVisible();
    for (const sample of ['Atlas', 'Shopping', 'Demo specialist', 'Home server']) {
      await expect(page.getByText(sample)).toHaveCount(0);
    }
    // Once claimed, nobody else can set up the installation.
    const again = await page.request.post(`${harness.baseUrl}/api/auth/setup`, {
      headers: { 'x-requested-with': 'black-shores' },
      data: { password: 'another long passphrase' },
    });
    expect(again.status()).toBe(409);
    const projects = await page.request.get(`${harness.baseUrl}/api/projects`);
    expect(await projects.json()).toEqual({ projects: [] });

    // The session cookie is HttpOnly and survives reloads.
    const cookies = await page.context().cookies();
    const session = cookies.find((c) => c.name === 'bs_session');
    expect(session?.httpOnly).toBe(true);
    expect(session?.sameSite).toBe('Strict');
    expect(await page.evaluate(() => document.cookie)).not.toContain('bs_session');
    await page.reload();
    await expect(page.getByRole('heading', { name: 'Projects', exact: true })).toBeVisible();

    // Writes from another origin are refused even with the session cookie.
    const cross = await page.request.post(`${harness.baseUrl}/api/projects`, {
      headers: { origin: 'https://evil.example', 'x-requested-with': 'black-shores' },
      data: { idempotencyKey: 'x', expectedVersion: 0, key: 'EVIL', name: 'Evil' },
    });
    expect(cross.status()).toBe(403);

    // Creating a real project works through the UI.
    await page.getByRole('button', { name: 'New project' }).click();
    await page.getByLabel('Name').fill('Operations');
    await page.getByLabel('Project key').fill('OPS');
    await page.getByRole('button', { name: 'Create project' }).click();
    await expect(page.getByRole('heading', { name: 'Operations', exact: true })).toBeVisible();

    // Sign out, reject a wrong password, then sign back in to the same data.
    await page.goto(`${harness.baseUrl}/#Settings`);
    await page.getByRole('button', { name: 'Sign out' }).click();
    await expect(page.getByRole('heading', { name: 'Sign in' })).toBeVisible();
    expect((await page.request.get(`${harness.baseUrl}/api/projects`)).status()).toBe(401);
    await page.getByLabel('Password').fill('definitely wrong');
    await page.getByRole('button', { name: 'Sign in' }).click();
    await expect(page.getByRole('alert')).toContainText('not correct');
    await page.getByLabel('Password').fill(PASSWORD);
    await page.getByRole('button', { name: 'Sign in' }).click();
    await page.goto(`${harness.baseUrl}/#Projects`);
    await expect(page.getByText('Operations')).toBeVisible();

    // An operator password reset ends the session; the open page asks to sign in again.
    harness.cli(['set-owner-password'], 'operator reset passphrase\n');
    await page.goto(`${harness.baseUrl}/#Settings`);
    await page.reload();
    await expect(page.getByRole('heading', { name: 'Sign in' })).toBeVisible();
    await page.getByLabel('Password').fill('operator reset passphrase');
    await page.getByRole('button', { name: 'Sign in' }).click();
    await expect(page.getByRole('heading', { name: 'Sign in' })).toBeHidden();
  });

  test('the owner connects the coordinator and grants it access from the browser', async ({ page }) => {
    await page.goto(harness.baseUrl);
    await page.getByLabel('Password').fill('operator reset passphrase');
    await page.getByRole('button', { name: 'Sign in' }).click();
    await page.goto(`${harness.baseUrl}/#Integrations`);
    const card = page.getByRole('region', { name: /coordinator/ });
    await expect(card.getByText('Not connected')).toBeVisible();

    // A short key is refused before anything is stored.
    await card.getByLabel('Hermes API address').fill('http://127.0.0.1:9');
    await card.getByLabel('API key').fill('short');
    await card.getByRole('button', { name: 'Connect' }).click();
    await expect(card.getByRole('alert')).toContainText('API key');
    await expect(card.getByText('Not connected')).toBeVisible();

    // Saved even while the coordinator is down; the check says so and the key is not echoed.
    const key = 'synthetic-coordinator-key-0001';
    await card.getByLabel('API key').fill(key);
    await card.getByRole('button', { name: 'Connect' }).click();
    await expect(card.getByRole('status').filter({ hasText: 'unreachable' })).toBeVisible();
    await expect(card.getByLabel('API key')).toHaveValue('');
    await expect(card.getByLabel('API key')).toHaveAttribute('placeholder', /Stored/);
    const doc = await page.request.get(`${harness.baseUrl}/api/coordinator/connection`);
    expect(JSON.stringify(await doc.json())).not.toContain(key);

    // The token is shown once with the Hermes configuration and works against MCP.
    await card.getByRole('button', { name: /access$/ }).click();
    const line = await card.getByLabel('Token line').textContent();
    const token = line!.replace('BLACK_SHORES_TOKEN=', '').trim();
    expect(token.length).toBeGreaterThan(20);
    await expect(card.getByLabel('Hermes configuration')).toContainText('/api/mcp');
    const mcp = (bearer: string) =>
      page.request.post(`${harness.baseUrl}/api/mcp`, {
        headers: { authorization: `Bearer ${bearer}`, 'x-requested-with': 'black-shores' },
        data: { jsonrpc: '2.0', id: 1, method: 'tools/list' },
      });
    expect((await mcp(token)).status()).toBe(200);

    // After a reload the token is gone from the page; revoking stops it working.
    await page.reload();
    await expect(card.getByLabel('Token line')).toHaveCount(0);
    await expect(card.getByText(/Access granted/)).toBeVisible();
    await card.getByRole('button', { name: 'Revoke access' }).click();
    await expect(card.getByText('Access was revoked.')).toBeVisible();
    expect((await mcp(token)).status()).toBe(401);

    await card.getByRole('button', { name: 'Disconnect' }).click();
    await expect(card.getByText('Not connected')).toBeVisible();
  });
});
