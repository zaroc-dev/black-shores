import { test, expect } from '@playwright/test';
// PC-10: The project Knowledge tab reads and edits the filesystem vault through the real API.
// Uses a synthetic temporary vault only.
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { Harness } from './slice1-harness.ts';

const review = `---
tags: [review]
keywords: [approval, Freigabe]
---

# Reviewing work

## What does Accept do?
Keywords: accept revision, green check

Accept records the owner's verdict on the displayed revision. See [Delivery](delivery.md).
`;

test.describe.serial('Knowledge vault (PC-10)', () => {
  const harness = new Harness();
  const vault = mkdtempSync(join(tmpdir(), 'bs-vault-e2e-'));
  harness.apiEnv = { BS_VAULT_DIR: vault };
  const put = (rel: string, text: string) => {
    mkdirSync(dirname(join(vault, rel)), { recursive: true });
    writeFileSync(join(vault, rel), text);
  };
  const csrf = { 'X-Requested-With': 'black-shores' };

  test.beforeAll(async () => {
    put('projects/WEB/review.md', review);
    put('projects/WEB/delivery.md', '# Delivery\n\nShip after review.\n');
    put('private/secret.md', '# Secret\n\nFreigabe private plan\n');
    put('projects/SHOP/plan.md', '# Shop\n\nFreigabe shop\n');
    await harness.start();
  });

  test.afterAll(async () => {
    await harness.stop();
    rmSync(vault, { recursive: true, force: true });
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

  test('search, edit, resolve a conflict, restore and answer a clarification across restart', async ({
    page,
  }) => {
    await page.goto(`${harness.baseUrl}/#Project/WEB`);
    await page.locator('.tabs').getByRole('button', { name: 'Knowledge', exact: true }).click();
    const vaultView = page.getByRole('region', { name: 'Knowledge vault' });
    await expect(vaultView.getByText('Project WEB and shared notes')).toBeVisible();
    await expect(vaultView.getByRole('button', { name: 'projects/WEB/review.md' })).toBeVisible();
    await expect(vaultView.getByText('private/secret.md')).toHaveCount(0);
    await expect(vaultView.getByText('projects/SHOP/plan.md')).toHaveCount(0);

    // Literal alias search scoped to the project: path, line and heading; no other project.
    await vaultView.getByLabel('Search knowledge').fill('Freigabe');
    await vaultView.getByRole('button', { name: 'Search' }).click();
    await expect(vaultView.getByText('1 matches in 1 of 2 notes')).toBeVisible();
    await vaultView.getByRole('button', { name: 'projects/WEB/review.md:3' }).click();

    // Rendered note with backlinks filtered to the view.
    await expect(vaultView.getByRole('heading', { name: 'What does Accept do?' })).toBeVisible();
    await expect(vaultView.getByRole('button', { name: 'projects/WEB/delivery.md' })).toBeVisible();

    // Edit and save: the file on disk changes.
    await vaultView.getByRole('button', { name: 'Edit', exact: true }).click();
    const editor = vaultView.getByLabel('Markdown');
    await editor.fill(review + '\nOwner addition.\n');
    await vaultView.getByRole('button', { name: 'Save note' }).click();
    await expect(vaultView.getByRole('status')).toHaveText('Saved to the vault.');
    expect(readFileSync(join(vault, 'projects/WEB/review.md'), 'utf8')).toContain('Owner addition.');

    // An ordinary editor changes the file while the tab is open: saving shows both versions.
    await vaultView.getByRole('button', { name: 'Edit', exact: true }).click();
    put('projects/WEB/review.md', review + '\nExternal line.\n');
    await editor.fill(review + '\nOwner addition.\nSecond owner line.\n');
    await vaultView.getByRole('button', { name: 'Save note' }).click();
    const conflict = vaultView.getByRole('alert', { name: 'Save conflict' });
    await expect(conflict).toContainText('− External line.');
    await expect(conflict).toContainText('+ Second owner line.');
    await conflict.getByRole('button', { name: 'Save my version over it' }).click();
    await expect(vaultView.getByRole('status')).toHaveText('Saved to the vault.');
    expect(readFileSync(join(vault, 'projects/WEB/review.md'), 'utf8')).toContain('Second owner line.');

    // History keeps the external edit with an unknown author; restore the original file.
    await vaultView.getByRole('button', { name: 'History', exact: true }).click();
    await expect(vaultView.getByText(/External editor · unknown author/).first()).toBeVisible();

    await harness.restartApi();
    await page.reload();
    await page.locator('.tabs').getByRole('button', { name: 'Knowledge', exact: true }).click();
    await vaultView.getByRole('button', { name: 'projects/WEB/review.md' }).click();
    await vaultView.getByRole('button', { name: 'History', exact: true }).click();
    await expect(vaultView.getByText('Revision 4')).toBeVisible();
    await vaultView
      .getByText('Revision 1', { exact: true })
      .locator('xpath=ancestor::div[1]')
      .getByRole('button', { name: 'Restore' })
      .click();
    await expect(vaultView.getByRole('status')).toHaveText('Restored revision 1.');
    expect(readFileSync(join(vault, 'projects/WEB/review.md'), 'utf8')).toBe(review);

    // A clarification asked twice appears once in the inbox and is answered there.
    const board = await (await page.request.get(`${harness.baseUrl}/api/projects/WEB/board`)).json();
    const issue = board.issues.find((i: { key: string }) => i.key === 'WEB-1');
    const ask = {
      issueId: issue.id,
      questionKey: 'printer-bed',
      question: 'Which bed temperature should the printer use?',
      checkedRefs: [{ path: 'projects/WEB/review.md', line: 8 }],
    };
    for (let i = 0; i < 2; i++) {
      const res = await page.request.post(`${harness.baseUrl}/api/clarifications`, {
        headers: csrf,
        data: ask,
      });
      expect(res.ok(), await res.text()).toBeTruthy();
    }
    await page.reload();
    // The prerendered Inbox button is visible before hydration; wait for client-only project
    // tabs so the click is not lost under load.
    await expect(
      page.locator('.tabs').getByRole('button', { name: 'Knowledge', exact: true }),
    ).toBeVisible();
    await page.getByRole('button', { name: /^Inbox, \d+ pending$/ }).click();
    const card = page.getByLabel('Question on WEB-1');
    await expect(card).toHaveCount(1);
    await expect(card).toContainText('projects/WEB/review.md:8');
    await card.getByLabel('Answer').fill('60 C');
    await card.getByRole('button', { name: 'Send answer' }).click();
    await expect(page.getByLabel('Question on WEB-1')).toHaveCount(0);
    const list = await (
      await page.request.get(`${harness.baseUrl}/api/clarifications?state=answered`)
    ).json();
    expect(list.clarifications).toHaveLength(1);
    expect(list.clarifications[0].answer).toBe('60 C');
  });
});
