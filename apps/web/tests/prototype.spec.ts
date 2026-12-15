import { test, expect, type Page } from '@playwright/test';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const btn = (page: Page, name: string | RegExp) =>
  page.getByRole('button', { name, exact: typeof name === 'string' });
const open = async (page: Page, name: string) => {
  await btn(page, 'Open navigation').click();
  await page.locator('nav').getByRole('button', { name, exact: true }).click();
};
test.beforeEach(async ({ page }, info) => {
  page.on('pageerror', (err) => {
    throw err;
  });
  if (info.project.name === 'standalone') {
    await page.goto(pathToFileURL(resolve('../../.local/demo/demo.html')).href);
  } else {
    // Use the real prerendered output, keeping the browser offline.
    await page.context().route('**/*', async (route) => {
      const url = new URL(route.request().url());
      if (url.origin !== 'http://localhost:5173') throw Error('Unexpected request ' + url);
      if (url.pathname === '/api/ready') return route.fulfill({ body: 'ready' });
      return route.fulfill({ path: resolve('build', url.pathname.slice(1) || 'index.html') });
    });
    await page.goto('http://localhost:5173/?demo=1');
  }
  await expect(page.getByRole('heading', { name: /Good .*Zaroc/ })).toBeVisible();
});
test('mixed child states, keyboard expansion, context filter and restoration', async ({ page }) => {
  await open(page, 'Atlas');
  const toggle = btn(page, /1\/2 subissues/);
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
  await toggle.press('Enter');
  await expect(btn(page, /WEB-13/)).toContainText('Done');
  await btn(page, /WEB-14/).click();
  await expect(page.getByRole('dialog')).toContainText('Blocked');
  await page.keyboard.press('Escape');
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
  await toggle.click();
  await btn(page, 'Filters').click();
  await page.getByLabel('Assignee').selectOption({ label: 'Echo' });
  await expect(btn(page, /WEB-14/)).toHaveCount(1);
  await expect(btn(page, /WEB-12/)).toHaveCount(1);
  await expect(btn(page, /WEB-13/)).toHaveCount(0);
  await btn(page, 'Clear').click();
  await expect(toggle).toHaveAttribute('aria-expanded', 'false');
});
test('feedback on v1, repeat run, compare, accept and separately finish', async ({ page }) => {
  await btn(page, /Dashboard preview/).click();
  await btn(page, /7 days/).click();
  await expect(page.getByRole('dialog')).toContainText('€86,542');
  await btn(page, 'Request changes').click();
  await page.getByLabel('Revision feedback').fill('Narrow the sidebar');
  await btn(page, 'Send feedback').click();
  await page.reload();
  await btn(page, /Dashboard preview/).click();
  await btn(page, 'Start next iteration').click();
  await btn(page, 'Submit sample result').click();
  await btn(page, 'Compare').click();
  await expect(page.getByRole('dialog')).toContainText('Narrow the sidebar');
  await btn(page, 'Accept revision').click();
  await expect(page.getByRole('dialog')).toContainText('In review');
  await btn(page, 'Complete issue').click();
  await btn(page, 'Recent artifacts').click();
  await page.getByLabel('Show all revisions').check();
  await expect(btn(page, /Dashboard preview/)).toHaveCount(2);
  await btn(page, /Dashboard preview.*v1/).click();
  await expect(page.getByRole('dialog')).toContainText('Narrow the sidebar');
  await expect(btn(page, 'Accept revision')).toHaveCount(0);
});
test('issue creation and manual workflow with coordinator offline', async ({ page }) => {
  await btn(page, 'Personal settings').click();
  await page.getByLabel('Shorekeeper available').uncheck();
  await open(page, 'All projects');
  await btn(page, 'New project').click();
  await page.getByLabel('Title').fill('Study');
  await page.getByLabel('Project key').fill('SCI');
  await btn(page, 'Create project').click();
  await btn(page, 'New issue').click();
  await page.getByLabel('Title').fill('Prepare notes');
  await page.getByLabel('Assignee').selectOption({ label: 'Echo' });
  await btn(page, 'Create issue').click();
  await btn(page, 'Authorize and queue').click();
  await btn(page, 'Start simulated run').click();
  await btn(page, 'Submit sample result').click();
  await expect(btn(page, 'Changes')).toHaveCount(0);
  await btn(page, 'Accept revision').click();
  await btn(page, 'Complete issue').click();
  await expect(btn(page, /SCI-1/)).toBeVisible();
});
test('primary reset retains dedicated history and pending approvals', async ({ page }) => {
  const input = page.getByLabel('Message Shorekeeper');
  await input.fill('What is blocked?');
  await input.press('Enter');
  await btn(page, 'Continue in thread').click();
  await input.fill('Follow up');
  await input.press('Enter');
  await btn(page, 'Return Home').click();
  await input.fill('/new');
  await input.press('Enter');
  await page.reload();
  await expect(btn(page, 'Resume conversation')).toHaveCount(0);
  await open(page, 'Shorekeeper');
  await btn(page, 'History').click();
  await btn(page, /What is blocked.*2 turns/).click();
  await expect(page.getByText('Follow up')).toBeVisible();
  await expect(btn(page, /Inbox, 3/)).toBeVisible();
});
test('narrow inbox, drafts and scoped approval', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  const input = page.getByLabel('Message Shorekeeper');
  await input.fill('draft');
  await btn(page, /Wake the desktop/).click();
  await btn(page, 'Open discussion').click();
  await btn(page, 'Return to decision').click();
  await expect(page.getByRole('dialog')).toContainText('Wake the desktop');
  await page.keyboard.press('Escape');
  await btn(page, 'Return Home').click();
  await expect(input).toHaveValue('draft');
  await btn(page, /Wake the desktop/).click();
  await btn(page, 'Approve').click();
  await page.keyboard.press('Escape');
  await expect(btn(page, /Inbox, 2/)).toBeVisible();
  await expect(input).toHaveValue('draft');
  expect(await page.evaluate(() => document.body.scrollWidth)).toBeLessThanOrEqual(390);
});
test('skill can be edited before activation and vault search finds aliases', async ({ page }) => {
  await open(page, 'Skills');
  await page.getByText('Visual review', { exact: false }).first().click();
  await btn(page, 'Review draft').click();
  await page.getByLabel('Proposed instructions').fill('Check both layouts.');
  await btn(page, 'Approve').click();
  await page.keyboard.press('Escape');
  await expect(page.getByText('Check both layouts.')).toBeVisible();
  await page.locator('nav').getByText('Knowledge').click();
  await page.getByPlaceholder(/Search Markdown/).fill('Freigabe');
  await expect(btn(page, /Review conventions/)).toBeVisible();
  await expect(btn(page, /Printer measurements/)).toHaveCount(0);
});
test('element feedback belongs to the reviewed revision', async ({ page }) => {
  await btn(page, /Dashboard preview/).click();
  await btn(page, 'Select element').click();
  await btn(page, 'Sidebar').click();
  await page.getByLabel('Revision feedback').fill('Narrow it');
  await btn(page, 'Send feedback').click();
  await expect(page.getByRole('dialog')).toContainText('Feedback on v1 · [Sidebar] Narrow it');
  await btn(page, 'Execution').click();
  await expect(page.getByRole('dialog')).toContainText('Changes requested · v1 · [Sidebar] Narrow it');
});
test('a stale tab cannot overwrite another review', async ({ page, context }) => {
  const second = await context.newPage();
  await second.goto(page.url());
  await btn(second, /Dashboard preview/).click();
  await btn(page, /Dashboard preview/).click();
  await btn(page, 'Accept revision').click();
  await expect(btn(second, 'Reload workspace')).toBeVisible();
  await btn(second, 'Reload workspace').click();
  await btn(second, /Dashboard preview/).click();
  await expect(btn(second, 'Complete issue')).toBeVisible();
});
test('coordinator profile, automation and infrastructure controls', async ({ page }) => {
  await open(page, 'Agents');
  await btn(page, 'Define profile').click();
  await page.getByLabel('Name', { exact: true }).fill('Nova');
  await page.getByLabel('Role', { exact: true }).fill('Reviewer');
  await page.getByLabel('Prompt').fill('Review scope');
  await btn(page, 'Ask Shorekeeper to create').click();
  await btn(page, 'Learnings').click();
  await page.getByLabel('Guidance').fill('Review layout first');
  await page.locator('nav').getByText('Automations').click();
  await btn(page, /Weekly discounts/).click();
  await btn(page, 'Run now').click();
  await expect(page.getByRole('dialog')).toContainText('Weekly discounts · Run 2');
  await page.keyboard.press('Escape');
  for (const name of ['Workers', 'Environments', 'Integrations', 'Credentials']) {
    await page.locator('nav').getByText(name).click();
    await expect(page.getByRole('heading', { name })).toBeVisible();
  }
  await btn(page, 'Revoke').first().click();
  await expect(btn(page, 'Restore')).toBeVisible();
});
test('issue discussion and worktree handoff remain visible on the lead issue', async ({ page }) => {
  await open(page, 'Atlas');
  await btn(page, /WEB-12/).click();
  await btn(page, 'Discussion').click();
  await expect(page.getByRole('dialog')).toContainText('opaque cursors');
  await page.getByLabel('Comment', { exact: true }).fill('Keep the ordering stable');
  await btn(page, 'Add comment').click();
  await btn(page, 'Execution').click();
  await expect(page.getByRole('dialog')).toContainText('1 of 2 contributions ready');
  await expect(page.getByRole('dialog')).toContainText('Keep the ordering stable');
});
test('drag to prioritize and queue, start and lock an active issue', async ({ page }) => {
  await open(page, 'Atlas');
  const backlog = page.getByRole('region', { name: 'Backlog' });
  const todo = page.getByRole('region', { name: 'Todo' });
  const running = page.getByRole('region', { name: 'In progress' });
  const issue = btn(page, /WEB-17/);
  await issue.dragTo(btn(page, /WEB-18/), { targetPosition: { x: 80, y: 100 } });
  await expect(backlog.locator('.issue').last()).toContainText('WEB-17');
  await page.reload();
  await expect(backlog.locator('.issue').last()).toContainText('WEB-17');
  await issue.dragTo(btn(page, /WEB-15/), { targetPosition: { x: 80, y: 15 } });
  await expect(todo.locator('.issue').first()).toContainText('WEB-17');
  await issue.dragTo(running);
  await expect(running).toContainText('WEB-17');
  await expect(issue).toHaveAttribute('draggable', 'false');
  await expect(page.getByLabel('Move WEB-17')).toHaveCount(0);
  await issue.dragTo(backlog);
  await expect(running).toContainText('WEB-17');
  await issue.click();
  await btn(page, 'Stop run').click();
  await page.keyboard.press('Escape');
  await expect(issue).toHaveAttribute('draggable', 'true');
  await page.getByLabel('Move WEB-17').selectOption('Backlog');
  await expect(backlog).toContainText('WEB-17');
});
test('dragging cannot bypass acceptance or a missing assignee', async ({ page }) => {
  await open(page, 'Atlas');
  const done = page.getByRole('region', { name: 'Done' });
  const issue = btn(page, /WEB-1 /);
  await issue.dragTo(done);
  await expect(page.getByRole('status')).toContainText('Accept the current revision');
  await expect(page.getByRole('region', { name: 'In review' })).toContainText('WEB-1');
  await issue.click();
  await btn(page, 'Accept revision').click();
  await page.keyboard.press('Escape');
  await issue.dragTo(done);
  await expect(done).toContainText('WEB-1 ');
  await page.getByLabel('Move WEB-18').selectOption('Todo');
  await btn(page, /WEB-18/).dragTo(page.getByRole('region', { name: 'In progress' }));
  await expect(page.getByRole('status')).toContainText('Choose an assignee');
});
test('full-width feed stacks complete previews and keeps project filters', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await btn(page, 'Recent artifacts').click();
  const first = btn(page, /Dashboard preview/),
    second = btn(page, /Weekly shopping report/);
  const a = (await first.boundingBox())!,
    b = (await second.boundingBox())!;
  expect(a.width).toBeGreaterThan(600);
  expect(a.x).toEqual(b.x);
  expect(b.y).toBeGreaterThan(a.y + a.height);
  await expect(second).toContainText('Fictional prices');
  await page.getByLabel('Project', { exact: true }).selectOption('LAB');
  await expect(page.locator('article')).toHaveCount(1);
  await btn(page, /Cable guide concept/).click();
  await expect(page.getByRole('dialog')).toContainText('LAB-3');
  await page.keyboard.press('Escape');
  await open(page, 'Atlas');
  await page.locator('.tabs').getByText('Artifacts').click();
  await expect(first).toBeVisible();
  await expect(second).toHaveCount(0);
  await page.setViewportSize({ width: 390, height: 844 });
  expect(await page.locator('main').evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
});
