import { test, expect, type Page } from '@playwright/test';
// Reuses the disposable PostgreSQL, API and proxy harness; the file name matches the `api`
// Playwright project so this runs against the real server alongside slice1.spec.ts.
import { Harness } from './slice1-harness.ts';

const btn = (page: Page, name: string | RegExp) =>
  page.getByRole('button', { name, exact: typeof name === 'string' });
const tab = (page: Page, name: string) =>
  page.getByRole('main').getByRole('button', { name, exact: true });

test.describe.serial('project and epic management against the real local API', () => {
  const harness = new Harness();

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
    // No request may leave the harness origin.
    await page.context().route('**/*', async (route) => {
      const url = new URL(route.request().url());
      if (url.origin !== harness.baseUrl) return route.abort('blockedbyclient');
      return route.continue();
    });
  });

  test('owner creates, edits, archives and restores a project with epics, surviving restart', async ({
    page,
  }) => {
    const api = async () =>
      (await (
        await page.request.get(`${harness.baseUrl}/api/projects?includeArchived=true`)
      ).json()) as { projects: { key: string; name: string; archivedAt: string | null }[] };

    await page.goto(`${harness.baseUrl}/#Projects`);
    await btn(page, 'New project').click();
    await page.getByLabel('Name').fill('Planning');
    await page.getByLabel('Project key').fill('PLAN');
    await page.getByLabel('Description').fill('Durable planning check');
    await btn(page, 'Create project').click();
    await expect(page.getByRole('heading', { name: 'Planning', exact: true })).toBeVisible();

    // The server enforces unique keys.
    await btn(page, 'Open navigation').click();
    await page.locator('nav').getByRole('button', { name: 'All projects', exact: true }).click();
    await btn(page, 'New project').click();
    await page.getByLabel('Name').fill('Duplicate');
    await page.getByLabel('Project key').fill('PLAN');
    await btn(page, 'Create project').click();
    await expect(page.getByRole('dialog').getByRole('alert')).toContainText('already uses');
    await btn(page, 'Close panel').click();

    await page.goto(`${harness.baseUrl}/#Project/PLAN/Settings`);
    await page.getByLabel('Project name').fill('Planning hub');
    await btn(page, 'Save project').click();
    await expect(page.getByRole('heading', { name: 'Planning hub', exact: true })).toBeVisible();

    await tab(page, 'Epics').click();
    await btn(page, 'New epic').click();
    await page.getByLabel('Title').fill('Alpha');
    await btn(page, 'Create epic').click();
    await expect(btn(page, /^Alpha/)).toBeVisible();

    await btn(page, 'New issue').click();
    await page.getByLabel('Title').fill('Root in epic');
    await page.getByLabel('Epic').selectOption({ label: 'Alpha' });
    await btn(page, 'Create issue').click();
    const dialog = page.getByRole('dialog');
    await expect(dialog.getByLabel('Epic')).not.toHaveValue('');
    await btn(page, 'Add subissue').click();
    await page.getByLabel('Title').fill('Child inherits');
    await btn(page, 'Create subissue').click();
    await expect(dialog).toContainText('Alpha · inherited from PLAN-1');
    await btn(page, 'Close panel').click();

    await tab(page, 'Epics').click();
    await btn(page, 'Rename Alpha').click();
    await page.getByLabel('Title').fill('Alpha one');
    await btn(page, 'Save epic').click();
    await expect(btn(page, /^Alpha one/)).toContainText('0/1 complete');
    await btn(page, /^Alpha one/).click();
    await expect(btn(page, /Root in epic/)).toBeVisible();

    await tab(page, 'Epics').click();
    await btn(page, 'Delete Alpha one').click();
    await expect(page.getByRole('alert')).toContainText('still has issues');

    await tab(page, 'Board').click();
    await btn(page, /Root in epic/).click();
    await dialog.getByLabel('Epic').selectOption('');
    await expect(dialog.getByLabel('Epic')).toHaveValue('');
    await btn(page, 'Close panel').click();
    await tab(page, 'Epics').click();
    await btn(page, 'Delete Alpha one').click();
    await expect(page.getByText('No epics yet.')).toBeVisible();

    await tab(page, 'Settings').click();
    await btn(page, 'Archive project').click();
    await expect(page.getByText('This project is archived')).toBeVisible();
    expect((await api()).projects.find((p) => p.key === 'PLAN')?.archivedAt).not.toBeNull();

    // Durable across an API restart and a browser reload.
    await harness.restartApi();
    await page.goto(`${harness.baseUrl}/#Projects`);
    const archived = page.getByRole('region', { name: 'Archived projects' });
    await expect(archived).toContainText('Planning hub');
    await btn(page, 'Restore Planning hub').click();
    await expect(archived).toHaveCount(0);
    const restored = (await api()).projects.find((p) => p.key === 'PLAN');
    expect(restored).toMatchObject({ name: 'Planning hub', archivedAt: null });
  });
});
