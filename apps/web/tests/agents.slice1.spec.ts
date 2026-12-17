import { test, expect } from '@playwright/test';
// PC-04: Profile definitions and coordinator-created agent identities against the real API.
import { Harness } from './slice1-harness.ts';

test.describe.serial('Agent profiles and coordinator identity creation (PC-04)', () => {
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

  test('define profile, request coordinator identity, version, export, persist and assign', async ({
    page,
  }) => {
    await page.goto(`${harness.baseUrl}/#Agents`);
    await expect(page.getByRole('heading', { name: 'Agents' })).toBeVisible();

    // 1. Owner defines a profile definition without creating an agent identity.
    await page.getByRole('button', { name: 'Define profile' }).click();
    await page.getByLabel('Name', { exact: true }).fill('Backend Specialist');
    await page.getByLabel('Role', { exact: true }).fill('Rust API engineer');
    await page.getByLabel('Runtime', { exact: true }).fill('codex');
    await page.getByLabel('Runtime / model', { exact: true }).fill('gpt-5-codex');
    await page.getByLabel('Environment', { exact: true }).fill('Web shell');
    await page.getByLabel('Skills (comma-separated)').fill('rust, sql');
    await page.getByLabel('Tools (comma-separated)').fill('git, cargo');
    await page.getByLabel('Instructions').fill('Write tested Axum handlers and migrations.');
    await page.getByRole('button', { name: 'Save profile definition' }).click();

    const defsSection = page.getByRole('region', { name: 'Profile definitions' });
    await expect(defsSection.getByText('Backend Specialist')).toBeVisible();
    await expect(page.getByRole('heading', { name: 'Mira' })).toHaveCount(0);

    // 2. Request the active coordinator to create a persistent specialist identity from the definition.
    await page.getByLabel('Requested agent name for Backend Specialist').fill('Mira');
    await defsSection.getByRole('button', { name: 'Request agent' }).click();

    // The fake coordinator fulfills the request and Mira appears in the agent directory.
    await expect(page.getByRole('heading', { name: 'Mira' })).toBeVisible({ timeout: 10_000 });
    const requestsSection = page.getByRole('region', { name: 'Agent creation requests' });
    await expect(requestsSection.getByText('fulfilled')).toBeVisible({ timeout: 10_000 });

    // 3. Open Mira, save a new immutable version (v2), and export JSON.
    await page.getByRole('button', { name: /Mira/ }).click();
    await expect(page.getByRole('heading', { name: 'Mira' })).toBeVisible();
    await page.getByRole('button', { name: 'Profile', exact: true }).click();
    await page.getByLabel('Role', { exact: true }).fill('Senior Rust API engineer');
    await page.getByLabel('Instructions').fill('Write tested Axum handlers, migrations and docs.');
    await page.getByRole('button', { name: 'Save new version' }).click();

    const versionsSection = page.getByRole('region', { name: 'Profile version history' });
    await expect(versionsSection.getByText('v2')).toBeVisible();
    await expect(versionsSection.getByText('v1')).toBeVisible();

    await page.getByRole('button', { name: 'Export JSON' }).click();
    await expect(page.locator('pre')).toContainText('"format": "black-shores.profile/v1"');
    await expect(page.locator('pre')).toContainText('"sourceVersion": 2');

    // 4. Restart API and reload to confirm durability across restarts.
    await harness.restartApi();
    await page.reload();
    await page.goto(`${harness.baseUrl}/#Agents`);
    await expect(page.getByRole('heading', { name: 'Mira' })).toBeVisible();
    await expect(page.getByText('Senior Rust API engineer').first()).toBeVisible();
  });
});
