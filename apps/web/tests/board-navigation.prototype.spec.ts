import { test, expect, type Page } from '@playwright/test';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

// B1 board and compact list navigation in the browser-storage demo. The file name matches the
// `kit` and `standalone` Playwright projects, so both the SvelteKit route and the single-file
// demo run the same components.

const btn = (page: Page, name: string | RegExp) =>
  page.getByRole('button', { name, exact: typeof name === 'string' });
const tab = (page: Page, name: string) =>
  page.getByRole('main').getByRole('button', { name, exact: true });
const open = async (page: Page, name: string) => {
  await btn(page, 'Open navigation').click();
  await page.locator('nav').getByRole('button', { name, exact: true }).click();
};
// Card and row buttons start with the issue key.
const issue = (page: Page, key: string) =>
  page.getByRole('button', { name: new RegExp('^' + key + '\\b') });

test.beforeEach(async ({ page }, info) => {
  page.on('pageerror', (err) => {
    throw err;
  });
  if (info.project.name === 'standalone') {
    await page.goto(pathToFileURL(resolve('../../.local/demo/demo.html')).href);
  } else {
    await page.context().route('**/*', async (route) => {
      const url = new URL(route.request().url());
      if (url.origin !== 'http://localhost:5173') throw Error('Unexpected request ' + url);
      if (url.pathname === '/api/ready') return route.fulfill({ body: 'ready' });
      return route.fulfill({ path: resolve('build', url.pathname.slice(1) || 'index.html') });
    });
    await page.goto('http://localhost:5173/?demo=1');
  }
  await expect(page.getByRole('heading', { name: /Good .*Zaroc/ })).toBeVisible();
  await open(page, 'Atlas');
});

test('B1 arrow keys move between visible board issues; review returns to the same issue', async ({
  page,
}) => {
  await issue(page, 'WEB-17').focus();
  await page.keyboard.press('ArrowDown');
  await expect(issue(page, 'WEB-18')).toBeFocused();
  // Left and right keep the row within the neighbouring column.
  await page.keyboard.press('ArrowRight');
  await expect(issue(page, 'WEB-16')).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(issue(page, 'WEB-15')).toBeFocused();
  await page.keyboard.press('ArrowRight');
  await expect(issue(page, 'WEB-12')).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(issue(page, 'WEB-15')).toBeFocused();

  // Expanded subissues join their column's order; collapsed ones are skipped.
  await issue(page, 'WEB-12').focus();
  await page.keyboard.press('ArrowDown');
  await expect(issue(page, 'WEB-19')).toBeFocused();
  const toggle = btn(page, /1\/2 subissues/);
  await toggle.press('Enter');
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  await issue(page, 'WEB-12').focus();
  await page.keyboard.press('ArrowDown');
  await expect(issue(page, 'WEB-13')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(issue(page, 'WEB-14')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(issue(page, 'WEB-19')).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await expect(issue(page, 'WEB-14')).toBeFocused();

  // Open the blocked child directly; closing review returns focus to it, still expanded.
  await page.keyboard.press('Enter');
  await expect(page.getByRole('dialog')).toContainText('Blocked');
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(issue(page, 'WEB-14')).toBeFocused();
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');

  // Home and End reach the first and last visible issue.
  await page.keyboard.press('Home');
  await expect(issue(page, 'WEB-17')).toBeFocused();
  await page.keyboard.press('End');
  await expect(issue(page, 'WEB-20')).toBeFocused();

  // Issues announce the keyboard shortcuts.
  await expect(issue(page, 'WEB-20')).toHaveAttribute('aria-keyshortcuts', /ArrowDown/);
});

test('B1 navigation keys stay with inputs, menus and modified presses', async ({ page }) => {
  const search = page.getByLabel('Search issues');
  await search.focus();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('End');
  await expect(search).toBeFocused();

  // The move menu keeps its keys: a keydown inside it is neither handled nor moved.
  const menu = page.getByLabel('Move WEB-15');
  await menu.focus();
  for (const key of ['ArrowDown', 'ArrowUp', 'ArrowLeft', 'ArrowRight', 'Home', 'End']) {
    const prevented = await menu.evaluate(
      (el, key) =>
        !el.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })),
      key,
    );
    expect(prevented, key).toBe(false);
    await expect(menu).toBeFocused();
  }

  // Modified arrows belong to the browser or assistive technology.
  await issue(page, 'WEB-17').focus();
  await page.keyboard.press('Shift+ArrowDown');
  await page.keyboard.press('Alt+ArrowDown');
  await expect(issue(page, 'WEB-17')).toBeFocused();
});

test('B1 compact list shares grouping, expansion, filters and moves with the board', async ({
  page,
}) => {
  // Expansion chosen on the board carries over to the list.
  await btn(page, /1\/2 subissues/).click();
  await tab(page, 'List').click();
  const progress = page.getByRole('region', { name: 'In progress' });
  await expect(progress).toContainText('WEB-12');
  const toggle = progress.getByRole('button', { name: /1\/2 subissues/ });
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  await expect(issue(page, 'WEB-13')).toBeVisible();
  // Subissues sit under their parent rather than as standalone rows.
  await expect(issue(page, 'WEB-14')).toHaveCount(1);
  await expect(page.getByRole('region', { name: 'Blocked' })).toHaveCount(0);
  // Rows are compact: one line per issue.
  const height = await issue(page, 'WEB-17').evaluate((el) => el.getBoundingClientRect().height);
  expect(height).toBeLessThan(48);

  // One vertical order through every visible row, grouped by status.
  await issue(page, 'WEB-18').focus();
  await page.keyboard.press('ArrowDown');
  await expect(issue(page, 'WEB-15')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowDown');
  await expect(issue(page, 'WEB-12')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(issue(page, 'WEB-13')).toBeFocused();
  // Left from a subissue returns to its parent; left and right collapse and expand it.
  await page.keyboard.press('ArrowLeft');
  await expect(issue(page, 'WEB-12')).toBeFocused();
  await page.keyboard.press('ArrowLeft');
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await expect(issue(page, 'WEB-12')).toBeFocused();
  await page.keyboard.press('ArrowDown');
  await expect(issue(page, 'WEB-19')).toBeFocused();
  await page.keyboard.press('ArrowUp');
  await page.keyboard.press('ArrowRight');
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowDown');
  await expect(issue(page, 'WEB-14')).toBeFocused();

  // Review a child from the list and come back to the same row.
  await page.keyboard.press('Enter');
  await expect(page.getByRole('dialog')).toContainText('Blocked');
  await page.keyboard.press('Escape');
  await expect(issue(page, 'WEB-14')).toBeFocused();
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');

  // The same filters: a child-only match keeps its parent and reveals the child.
  await toggle.click();
  await btn(page, 'Filters').click();
  await page.getByLabel('Assignee').selectOption({ label: 'Echo' });
  await expect(issue(page, 'WEB-12')).toHaveCount(1);
  await expect(issue(page, 'WEB-14')).toBeVisible();
  await expect(issue(page, 'WEB-13')).toHaveCount(0);
  await expect(toggle).toContainText('1 matched');
  await btn(page, 'Clear').click();
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');

  // The same move actions: authorize a backlog row into Todo.
  await page.getByLabel('Move WEB-17').selectOption({ label: 'Todo · Authorize and queue' });
  await expect(page.getByRole('region', { name: 'Todo' })).toContainText('WEB-17');
  await expect(page.getByRole('region', { name: 'Backlog' })).not.toContainText('WEB-17');
});

test('B1 My issues uses the compact list without reordering across projects', async ({ page }) => {
  await page.locator('nav').getByRole('button', { name: 'My issues', exact: true }).click();
  const review = page.getByRole('region', { name: 'In review' });
  await expect(review).toContainText('WEB-1');
  await expect(review).toContainText('DAY-8');
  // DAY-8 is its project's only issue in review, so it has no neighbour to swap with.
  const menu = page.getByLabel('Move DAY-8');
  await expect(menu.locator('option', { hasText: /^Move (up|down)$/ })).toHaveCount(0);
  await issue(page, 'WEB-1').focus();
  await page.keyboard.press('ArrowDown');
  await expect(issue(page, 'DAY-8')).toBeFocused();
});

test('B1 closing review keeps the board scrolled to the reviewed column', async ({ page }) => {
  await page.setViewportSize({ width: 720, height: 640 });
  const columns = page.getByRole('region', { name: 'Backlog' }).locator('..');
  await issue(page, 'WEB-17').focus();
  for (let n = 0; n < 3; n++) await page.keyboard.press('ArrowRight');
  await expect(issue(page, 'WEB-1')).toBeFocused();
  await expect(issue(page, 'WEB-1')).toBeInViewport();
  const left = await columns.evaluate((el) => el.scrollLeft);
  expect(left).toBeGreaterThan(0);

  await page.keyboard.press('Enter');
  await expect(page.getByRole('dialog')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(issue(page, 'WEB-1')).toBeFocused();
  expect(await columns.evaluate((el) => el.scrollLeft)).toBe(left);
});
