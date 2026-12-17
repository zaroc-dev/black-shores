import { test, expect, type Page } from '@playwright/test';
// B1 board and compact list navigation against the real local API. The file name matches the
// `api` Playwright project; the harness gives it a disposable PostgreSQL with demo fixtures.
import { Harness } from './slice1-harness.ts';

const btn = (page: Page, name: string | RegExp) =>
  page.getByRole('button', { name, exact: typeof name === 'string' });
const tab = (page: Page, name: string) =>
  page.getByRole('main').getByRole('button', { name, exact: true });
const issue = (page: Page, key: string) =>
  page.getByRole('button', { name: new RegExp('^' + key + '\\b') });

test.describe.serial('board navigation against the real local API', () => {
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

  test('keyboard review from the board returns to the expanded child', async ({ page }) => {
    await page.goto(`${harness.baseUrl}/#Project/WEB/Board`);
    const toggle = btn(page, /1\/2 subissues/);
    await expect(toggle).toHaveAttribute('aria-expanded', 'false');

    await issue(page, 'WEB-5').focus();
    await page.keyboard.press('ArrowDown');
    await expect(issue(page, 'WEB-6')).toBeFocused();

    await toggle.press('Enter');
    await issue(page, 'WEB-2').focus();
    await page.keyboard.press('ArrowDown');
    await expect(issue(page, 'WEB-3')).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(issue(page, 'WEB-4')).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('dialog')).toContainText('Choose palette');
    await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await expect(issue(page, 'WEB-4')).toBeFocused();
    await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  });

  test('compact list filters, navigates and moves through the server', async ({ page }) => {
    await page.goto(`${harness.baseUrl}/#Project/WEB/List`);
    const todo = page.getByRole('region', { name: 'Todo' });
    await expect(todo).toContainText('WEB-5');

    // A persisted withdrawal from the list, read back after reload.
    await page.getByLabel('Move WEB-5').selectOption({ label: 'Backlog · Return to backlog' });
    const backlog = page.getByRole('region', { name: 'Backlog' });
    await expect(backlog).toContainText('WEB-5');
    await page.reload();
    await expect(page.getByRole('region', { name: 'Backlog' })).toContainText('WEB-5');
    await expect(page.getByRole('region', { name: 'Todo' })).not.toContainText('WEB-5');

    // A child-only status filter keeps the parent row and reveals the blocked child.
    await btn(page, 'Filters').click();
    await page.getByLabel('Status').selectOption('Blocked');
    await expect(issue(page, 'WEB-2')).toHaveCount(1);
    await expect(issue(page, 'WEB-4')).toBeVisible();
    await expect(issue(page, 'WEB-3')).toHaveCount(0);
    await issue(page, 'WEB-2').focus();
    await page.keyboard.press('ArrowDown');
    await expect(issue(page, 'WEB-4')).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('dialog')).toContainText('Choose palette');
    await page.keyboard.press('Escape');
    await expect(issue(page, 'WEB-4')).toBeFocused();
    await btn(page, 'Clear').click();
    await expect(btn(page, /1\/2 subissues/)).toHaveAttribute('aria-expanded', 'false');

    // Switching layouts keeps the project and its order.
    await tab(page, 'Board').click();
    await expect(page.getByRole('region', { name: 'Backlog' })).toContainText('WEB-5');
  });
});
