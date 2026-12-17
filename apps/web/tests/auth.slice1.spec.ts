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

    const token = harness.cli(['create-setup-token', '--ttl-minutes', '5']);
    expect(token).toMatch(/^bs_setup_/);
    await page.getByLabel('Setup token').fill('bs_setup_not-the-token');
    await page.getByLabel('New password').fill(PASSWORD);
    await page.getByLabel('Confirm password').fill(PASSWORD);
    await page.getByRole('button', { name: 'Create account' }).click();
    await expect(page.getByRole('alert')).toContainText('invalid, expired or already used');

    await page.getByLabel('Setup token').fill(token);
    await page.getByLabel('Your name').fill('Ada');
    await page.getByRole('button', { name: 'Create account' }).click();

    // A fresh installation is empty: no example projects, agents or conversations.
    await expect(page.getByRole('heading', { name: 'Set up the owner account' })).toBeHidden();
    await page.goto(`${harness.baseUrl}/#Projects`);
    await expect(page.getByRole('heading', { name: 'Projects', exact: true })).toBeVisible();
    for (const sample of ['Atlas', 'Shopping', 'Demo specialist', 'Home server']) {
      await expect(page.getByText(sample)).toHaveCount(0);
    }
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
});
