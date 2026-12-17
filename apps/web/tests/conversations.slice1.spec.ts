import { test, expect, type Page } from '@playwright/test';
// Persistent conversations against the real API with the deterministic test coordinator.
import { Harness } from './slice1-harness.ts';

const composer = (page: Page) => page.getByLabel('Message Shorekeeper');

async function say(page: Page, text: string) {
  await composer(page).fill(text);
  await composer(page).press('Enter');
}

test.describe.serial('Home conversations through the coordinator adapter', () => {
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

  test('send, persist across reload and restart, branch, reset and fail honestly', async ({ page }) => {
    await page.goto(harness.baseUrl);
    await expect(composer(page)).toBeEnabled();
    await say(page, 'What is blocked?');

    // The reply arrives on the same thread and is never presented as the live coordinator.
    const reply = page.locator('.reply').filter({ hasText: 'What is blocked?' });
    await expect(reply).toBeVisible({ timeout: 10_000 });
    await expect(page.getByText('Test coordinator · not live').last()).toBeVisible();
    await expect(composer(page)).toHaveValue('');

    // Persisted on the server: survives a reload and an API restart.
    await page.reload();
    await page.goto(`${harness.baseUrl}/#Conversation`);
    await expect(reply).toBeVisible();
    await harness.restartApi();
    await page.reload();
    await expect(reply).toBeVisible();

    // Continue in a dedicated thread, which has its own history.
    await page.getByRole('button', { name: 'Continue in thread' }).last().click();
    await expect(page.getByRole('heading', { name: 'What is blocked?' })).toBeVisible();
    await say(page, 'Only the dashboard');
    await expect(page.locator('.reply').filter({ hasText: 'Only the dashboard' })).toBeVisible({
      timeout: 10_000,
    });

    // A failed run says so and can be retried; there is no canned answer.
    await say(page, 'Break this [fail]');
    await expect(page.getByRole('alert').filter({ hasText: 'Not delivered' })).toContainText(
      'fake failure',
      { timeout: 10_000 },
    );
    await expect(page.getByRole('button', { name: 'Retry' })).toBeVisible();

    // /new on Home archives the primary conversation without contacting the coordinator.
    await page.getByRole('button', { name: 'Return Home' }).click();
    await say(page, '/new');
    await expect(page.getByRole('button', { name: 'Resume conversation' })).toBeHidden();
    const api = (await (await page.request.get(`${harness.baseUrl}/api/conversations`)).json()) as {
      primaryId: string;
      threads: { id: string; title: string; archivedAt: string | null; messages: unknown[] }[];
    };
    const primary = api.threads.find((t) => t.id === api.primaryId)!;
    expect(primary.messages).toEqual([]);
    expect(api.threads.some((t) => t.archivedAt && t.title === 'What is pending?')).toBe(true);

    // History lists the archived conversation, which stays readable but closed.
    await say(page, 'Fresh start');
    await expect(page.locator('.reply').filter({ hasText: 'Fresh start' })).toBeVisible({
      timeout: 10_000,
    });
    await page.getByRole('button', { name: 'History' }).click();
    await page.getByRole('button', { name: /What is pending\?/ }).click();
    await expect(reply).toBeVisible();
    await expect(composer(page)).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Return to primary conversation' })).toBeVisible();
  });

  test('approve coordinator requests in chat, see tool calls, and work autonomously', async ({
    page,
  }) => {
    await page.goto(`${harness.baseUrl}/#Conversation`);
    await expect(composer(page)).toBeEnabled();

    // The run pauses on a prompt; tool calls of the run are listed under the message.
    await say(page, 'Clean the build [approve] [tools]');
    const request = page.getByRole('group', { name: 'Approval request' }).last();
    await expect(request).toContainText('rm -rf build/', { timeout: 10_000 });
    await expect(page.getByText('waiting for your approval')).toBeVisible();
    await expect(request.getByRole('button', { name: 'Always' })).toHaveCount(0);
    await expect(page.getByText('1 tool call').last()).toBeVisible();
    await page.getByText('1 tool call').last().click();
    await expect(page.getByRole('list', { name: 'Tool calls' }).last()).toContainText('ls -la');

    // Answering resumes the run; the decision stays visible with the reply.
    await request.getByRole('button', { name: 'Allow once' }).click();
    await expect(page.locator('.reply').filter({ hasText: 'Approved (once)' })).toBeVisible({
      timeout: 10_000,
    });
    await expect(request).toContainText('Allowed once by you');
    await expect(request.getByRole('button')).toHaveCount(0);

    // Autonomous: the next prompt is approved without asking, and survives a reload.
    await page.getByRole('button', { name: 'Ask first' }).click();
    await expect(page.getByRole('button', { name: 'Autonomous' })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
    await say(page, 'Carry on [approve]');
    await expect(page.locator('.reply').filter({ hasText: 'Approved (once)' })).toHaveCount(2, {
      timeout: 10_000,
    });
    await expect(page.getByRole('group', { name: 'Approval request' }).last()).toContainText(
      'Allowed once automatically',
    );
    await page.reload();
    await expect(page.getByRole('button', { name: 'Autonomous' })).toBeVisible();
    await page.getByRole('button', { name: 'Autonomous' }).click();
    await expect(page.getByRole('button', { name: 'Ask first' })).toBeVisible();
  });
});
