import { test, expect, type Page } from '@playwright/test';
import { Harness } from './slice1-harness.ts';

const btn = (page: Page, name: string | RegExp) =>
  page.getByRole('button', { name, exact: typeof name === 'string' });

const openNav = async (page: Page, name: string) => {
  const navBtn = btn(page, 'Open navigation');
  await expect(navBtn.or(page.locator('nav')).first()).toBeVisible();
  if (await navBtn.isVisible()) await navBtn.click();
  await page.locator('nav').getByRole('button', { name, exact: true }).click();
};

test.describe.serial('PC-11 forge setup templates and trusted credential broker (real API)', () => {
  test('default mode blocks real setup, rejects raw secrets, and renders GitHub/GitLab setup templates', async ({
    page,
  }) => {
    const harness = new Harness();
    const externalUrls: string[] = [];
    await harness.start();
    try {
      page.on('pageerror', (err) => {
        throw err;
      });
      await page.context().route('**/*', async (route) => {
        const url = new URL(route.request().url());
        if (url.origin !== harness.baseUrl) {
          externalUrls.push(url.href);
          await route.abort('blockedbyclient');
          return;
        }
        await route.continue();
      });

      await page.goto(harness.baseUrl);
      await openNav(page, 'Credentials');

      const region = page.getByRole('region', { name: /Forge accounts and credential broker/i });
      await expect(region).toBeVisible();

      // Setup templates enumerate GitHub & GitLab modes with explicit placeholders and blocked state.
      const templateRegion = page.getByRole('region', { name: /Forge setup template and checklist/i });
      await expect(templateRegion).toBeVisible();
      await expect(templateRegion).toContainText('External setup blocked');
      await expect(templateRegion).toContainText('X-Hub-Signature-256');
      await expect(templateRegion).toContainText('<YOUR_FORGE_HOST>');

      await templateRegion.getByLabel('Template provider').selectOption('gitlab');
      await templateRegion.getByLabel('Template integration mode').selectOption('gitlab_token');
      await expect(templateRegion).toContainText('X-Gitlab-Token');
      await expect(templateRegion).toContainText('External setup blocked');
      await expect(templateRegion).toContainText('<YOUR_BLACK_SHORES_HOST>');

      // Create an explicit forge account.
      await region.getByLabel('Forge provider').selectOption('github');
      await region.getByLabel('Forge host').fill('github.example.test');
      await region.getByLabel('Account kind').selectOption('dedicated_automation');
      await region.getByLabel('Expected account ID').fill('acct-gh-bot-1');
      await region.getByLabel('Account login').fill('black-shores-bot');
      await region.getByLabel('Git author name').fill('Black Shores Bot');
      await region.getByLabel('Git author email').fill('bot@example.test');
      await region.getByLabel('Git committer name').fill('Black Shores Bot');
      await region.getByLabel('Git committer email').fill('bot@example.test');
      await btn(page, 'Add forge account').click();
      await expect(region).toContainText('black-shores-bot');
      await expect(region).toContainText('bot@example.test');

      // Raw secret literal is rejected and never saved.
      await region.getByLabel('Binding label', { exact: true }).fill('Raw token rejected');
      await region
        .getByLabel('Secret reference', { exact: true })
        .fill('ghp_1234567890abcdefghijklmnopqrstuvwxyz');
      await region.getByLabel('Permitted repositories', { exact: true }).fill('acme/atlas');
      await btn(page, 'Add credential binding').click();
      await expect(region.getByRole('alert')).toContainText(/secret reference|raw secret/i);

      // Valid secret reference saves as unverified and stays blocked when verified in default mode.
      await region.getByLabel('Binding label', { exact: true }).fill('GitHub Bot CLI');
      await region.getByLabel('Secret reference', { exact: true }).fill('ref://fake/github-bot');
      await btn(page, 'Add credential binding').click();
      await expect(region).toContainText('GitHub Bot CLI');
      await expect(region).toContainText('unverified');

      await btn(page, 'Verify GitHub Bot CLI').click();
      await expect(region.getByRole('alert')).toContainText(/blocked|external setup/i);
      await expect(region).toContainText('unverified');
      expect(externalUrls).toEqual([]);
    } finally {
      await harness.stop();
    }
  });

  test('synthetic fake conformance: verify, project forge settings opt-in intake, restart persistence, and revoke', async ({
    page,
  }) => {
    const harness = new Harness();
    harness.apiEnv = { BS_FORGE_BROKER: 'fake' };
    const externalUrls: string[] = [];
    await harness.start();
    try {
      page.on('pageerror', (err) => {
        throw err;
      });
      await page.context().route('**/*', async (route) => {
        const url = new URL(route.request().url());
        if (url.origin !== harness.baseUrl) {
          externalUrls.push(url.href);
          await route.abort('blockedbyclient');
          return;
        }
        await route.continue();
      });

      await page.goto(harness.baseUrl);
      await openNav(page, 'Credentials');

      const region = page.getByRole('region', { name: /Forge accounts and credential broker/i });
      await region.getByLabel('Forge provider').selectOption('github');
      await region.getByLabel('Forge host').fill('github.example.test');
      await region.getByLabel('Account kind').selectOption('existing_personal');
      await region.getByLabel('Expected account ID').fill('acct-gh-bot-1');
      await region.getByLabel('Account login').fill('owner-gh');
      await region.getByLabel('Git author name').fill('Owner Bot');
      await region.getByLabel('Git author email').fill('owner-bot@example.test');
      await region.getByLabel('Git committer name').fill('Owner Committer');
      await region.getByLabel('Git committer email').fill('owner-committer@example.test');
      await btn(page, 'Add forge account').click();
      await expect(region).toContainText('owner-gh');

      // Add forge_cli binding and separate git_ssh transport binding.
      await region.getByLabel('Binding label', { exact: true }).fill('Owner Forge CLI');
      await region.getByLabel('Binding role', { exact: true }).selectOption('forge_cli');
      await region.getByLabel('Binding integration mode', { exact: true }).selectOption('gh_cli');
      await region.getByLabel('Secret reference kind', { exact: true }).selectOption('fake_test_ref');
      await region.getByLabel('Secret reference', { exact: true }).fill('ref://fake/github-bot');
      await region.getByLabel('Permitted repositories', { exact: true }).fill('acme/atlas');
      await btn(page, 'Add credential binding').click();
      await expect(region).toContainText('Owner Forge CLI');

      await region.getByLabel('Binding label', { exact: true }).fill('Owner Git SSH');
      await region.getByLabel('Binding role', { exact: true }).selectOption('git_ssh');
      await region.getByLabel('Binding integration mode', { exact: true }).selectOption('git_ssh');
      await region.getByLabel('Secret reference kind', { exact: true }).selectOption('fake_test_ref');
      await region.getByLabel('Secret reference', { exact: true }).fill('ref://fake/github-bot-git');
      await region.getByLabel('Permitted repositories', { exact: true }).fill('acme/atlas');
      await btn(page, 'Add credential binding').click();
      await expect(region).toContainText('Owner Git SSH');

      // Verify both bindings -> transition to verified; never expose synthetic secret in DOM.
      await btn(page, 'Verify Owner Forge CLI').click();
      await expect(region).toContainText('verified');
      await btn(page, 'Verify Owner Git SSH').click();
      await expect(page.locator('body')).not.toContainText('SYNTHETIC_SECRET_');

      // Configure Atlas project forge settings showing Git identity and opt-in intake OFF.
      await openNav(page, 'Atlas');
      await page.locator('.tabs').getByRole('button', { name: 'Settings', exact: true }).click();
      const projForge = page.getByRole('region', { name: /Repository and forge identity/i });
      await expect(projForge).toBeVisible();
      await projForge
        .getByLabel('Selected forge account', { exact: true })
        .selectOption({ label: 'owner-gh (github · github.example.test)' });
      await projForge.getByLabel('Repository path', { exact: true }).fill('acme/atlas');
      await projForge
        .getByLabel('Forge CLI binding', { exact: true })
        .selectOption({ label: 'Owner Forge CLI (verified)' });
      await projForge
        .getByLabel('Git transport binding', { exact: true })
        .selectOption({ label: 'Owner Git SSH (git_ssh · verified)' });
      await expect(projForge.getByLabel(/Import issues assigned/)).not.toBeChecked();
      await btn(page, 'Save forge settings').click();
      await expect(projForge).toContainText('owner-bot@example.test');
      await expect(projForge).toContainText('owner-committer@example.test');
      await expect(projForge).toContainText('Verified');

      // Restart API server and reload browser -> persisted state remains intact!
      await harness.restartApi();
      await page.reload();
      await openNav(page, 'Atlas');
      await page.locator('.tabs').getByRole('button', { name: 'Settings', exact: true }).click();
      await expect(projForge.getByLabel('Repository path', { exact: true })).toHaveValue('acme/atlas');
      await expect(projForge).toContainText('owner-bot@example.test');
      await expect(projForge.getByLabel(/Import issues assigned/)).not.toBeChecked();

      // Revoke Owner Forge CLI binding -> status becomes revoked and project settings reflects blocked state.
      await openNav(page, 'Credentials');
      await btn(page, 'Revoke Owner Forge CLI').click();
      await expect(region).toContainText('revoked');

      await openNav(page, 'Atlas');
      await page.locator('.tabs').getByRole('button', { name: 'Settings', exact: true }).click();
      await expect(projForge).toContainText(/Setup blocked/i);
      expect(externalUrls).toEqual([]);
    } finally {
      await harness.stop();
    }
  });
});
