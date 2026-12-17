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
  // Mocked-API tests navigate themselves.
  if (info.tags.includes('@mock-api')) return;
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
  await page.getByLabel('Name').fill('Study');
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

// Synthetic local API for HTTP-mode resilience tests. No network leaves the browser.
async function mockApi(page: Page, options: { assignTarget?: boolean } = {}) {
  const project = { id: 'p-web', key: 'WEB', name: 'Atlas', version: 1 };
  const issue = {
    id: 'i-web-1',
    key: 'WEB-1',
    projectKey: 'WEB',
    number: 1,
    title: 'Mock report issue',
    description: '',
    acceptanceCriteria: '',
    scopeId: 's',
    status: 'in_review',
    priority: 'high',
    position: 1,
    parentId: null,
    childIds: [],
    assignee: { id: 'fake', name: 'Demo specialist' } as { id: string; name: string } | null,
    blockedReason: null,
    activeRun: false,
    version: 4,
  };
  const state = {
    issue,
    up: true,
    delayMs: 0,
    // How the next committed review response is lost: dropped connection or truncated JSON.
    loseNextReviewResponse: '' as '' | 'abort' | 'truncated',
    reviewKeys: [] as string[],
    committed: new Map<string, unknown>(),
    // Number of upcoming workspace loads that fail with a transient 503.
    failWorkspaceLoads: 0,
    failedWorkspaceLoads: 0,
    workspaceLoads: 0,
    loseNextCreateResponse: '' as '' | 'abort' | 'truncated',
    createKeys: [] as string[],
    createdTitles: [] as string[],
    loseNextAssignResponse: '' as '' | 'abort' | 'truncated',
    assignKeys: [] as string[],
    runsStarted: 0,
    loseNextCompleteResponse: '' as '' | 'abort' | 'truncated',
    completeKeys: [] as string[],
    completions: 0,
    loseNextPriorityResponse: '' as '' | 'abort' | 'truncated',
    priorityKeys: [] as string[],
    // Priority writes that changed the target (replays excluded).
    priorityEffects: 0,
    // The optional second issue, for direct server-side changes such as another tab's write.
    target: issue,
    // Completes the target's active fixture run with a new revision awaiting review.
    finishTargetRun: () => {},
  };
  const issues = [issue];
  // Optional second issue that owner assignment starts fixture runs on.
  const target = {
    ...issue,
    id: 'i-web-2',
    key: 'WEB-2',
    number: 2,
    title: 'Assign target',
    status: 'todo',
    position: 2,
    assignee: null as { id: string; name: string } | null,
    version: 1,
  };
  const targetArtifact = {
    id: 'a2',
    issueId: target.id,
    issueKey: target.key,
    projectKey: 'WEB',
    name: 'Assign target report',
    kind: 'markdown',
    currentRevisionId: '',
    revisions: [] as (typeof revision)[],
  };
  state.target = target;
  if (options.assignTarget) issues.push(target);
  state.finishTargetRun = () => {
    const n = targetArtifact.revisions.length + 1;
    targetArtifact.revisions.push({
      id: 'r2-' + n,
      number: n,
      previousId: targetArtifact.currentRevisionId || null,
      runId: 'run2-' + n,
      producer: 'Demo specialist',
      createdAt: '2026-01-01T00:00:00Z',
      summary: 'Attempt ' + n,
      verdict: null,
      files: [],
      reviews: [],
    });
    targetArtifact.currentRevisionId = 'r2-' + n;
    target.status = 'in_review';
    target.activeRun = false;
    target.version += 1;
  };
  const revision = {
    id: 'r1',
    number: 1,
    previousId: null as string | null,
    runId: 'run1',
    producer: 'Demo specialist',
    createdAt: '2026-01-01T00:00:00Z',
    summary: 'First draft',
    verdict: null as string | null,
    files: [
      {
        name: 'report.md',
        mediaType: 'text/markdown',
        digest: '0123456789abcdef0123',
        url: '/api/revisions/r1/files/report.md',
      },
    ],
    reviews: [] as unknown[],
  };
  const artifact = {
    id: 'a1',
    issueId: issue.id,
    issueKey: issue.key,
    projectKey: 'WEB',
    name: 'Mock report',
    kind: 'markdown',
    currentRevisionId: 'r1',
    revisions: [revision],
  };
  await page.context().route('**/*', async (route) => {
    const req = route.request();
    const url = new URL(req.url());
    if (url.origin !== 'http://localhost:5173') throw Error('Unexpected request ' + url);
    const path = url.pathname;
    if (!path.startsWith('/api/')) {
      return route.fulfill({ path: resolve('build', path.slice(1) || 'index.html') });
    }
    if (state.delayMs) await new Promise((r) => setTimeout(r, state.delayMs));
    if (!state.up) return route.abort('connectionrefused');
    const json = (body: unknown, status = 200) => route.fulfill({ status, json: body });
    if (path === '/api/ready') return route.fulfill({ body: 'ready' });
    if (path === '/api/auth/session')
      return json({
        mode: 'local_test_stub',
        authenticated: true,
        setupRequired: false,
        actor: { id: 'owner', name: 'Owner' },
      });
    if (path === '/api/projects') {
      if (state.failWorkspaceLoads > 0) {
        state.failWorkspaceLoads -= 1;
        state.failedWorkspaceLoads += 1;
        return json({ error: 'unavailable', message: 'Restarting' }, 503);
      }
      state.workspaceLoads += 1;
      return json({ projects: [project] });
    }
    // The write committed, but the browser may never receive a usable response.
    const committedResponse = (result: unknown, lose: '' | 'abort' | 'truncated') => {
      if (lose === 'abort') return route.abort('connectionreset');
      if (lose === 'truncated')
        return route.fulfill({
          status: 200,
          contentType: 'application/json',
          body: JSON.stringify(result).slice(0, 24),
        });
      return json(result);
    };
    if (path === '/api/projects/WEB/issues' && req.method() === 'POST') {
      const body = req.postDataJSON() as {
        idempotencyKey: string;
        expectedVersion: number;
        title: string;
        description: string;
        acceptanceCriteria: string;
        priority: string;
      };
      state.createKeys.push(body.idempotencyKey);
      if (state.committed.has(body.idempotencyKey))
        return json(state.committed.get(body.idempotencyKey));
      if (body.expectedVersion !== project.version)
        return json({ error: 'stale_version', currentVersion: project.version }, 409);
      project.version += 1;
      const n = issues.length + 1;
      const created = {
        ...issue,
        id: 'i-web-' + n,
        key: 'WEB-' + n,
        number: n,
        title: body.title,
        description: body.description,
        acceptanceCriteria: body.acceptanceCriteria,
        status: 'backlog',
        priority: body.priority,
        position: n,
        assignee: null,
        activeRun: false,
        version: 1,
      };
      issues.push(created);
      state.createdTitles.push(body.title);
      const result = { issue: created };
      state.committed.set(body.idempotencyKey, result);
      const lose = state.loseNextCreateResponse;
      state.loseNextCreateResponse = '';
      return committedResponse(result, lose);
    }
    if (options.assignTarget && path === `/api/issues/${target.id}/assign`) {
      const body = req.postDataJSON() as { idempotencyKey: string; expectedVersion: number };
      state.assignKeys.push(body.idempotencyKey);
      if (state.committed.has(body.idempotencyKey))
        return json(state.committed.get(body.idempotencyKey));
      if (body.expectedVersion !== target.version)
        return json({ error: 'stale_version', currentVersion: target.version }, 409);
      target.version += 1;
      target.status = 'in_progress';
      target.assignee = { id: 'fake', name: 'Demo specialist' };
      target.activeRun = true;
      state.runsStarted += 1;
      const result = { issue: { ...target } };
      state.committed.set(body.idempotencyKey, result);
      const lose = state.loseNextAssignResponse;
      state.loseNextAssignResponse = '';
      return committedResponse(result, lose);
    }
    if (options.assignTarget && path === `/api/issues/${target.id}/reviews`) {
      const body = req.postDataJSON() as {
        idempotencyKey: string;
        expectedVersion: number;
        verdict: string;
        feedback: string;
      };
      if (state.committed.has(body.idempotencyKey))
        return json(state.committed.get(body.idempotencyKey));
      if (body.expectedVersion !== target.version)
        return json({ error: 'stale_version', currentVersion: target.version }, 409);
      target.version += 1;
      const latest = targetArtifact.revisions.at(-1)!;
      latest.verdict = body.verdict;
      latest.reviews.push({
        id: 'rv2-' + target.version,
        revisionId: latest.id,
        verdict: body.verdict,
        feedback: body.feedback,
        createdAt: '2026-01-01T00:00:00Z',
        author: 'Zaroc',
      });
      const result = { issue: { ...target } };
      state.committed.set(body.idempotencyKey, result);
      return json(result);
    }
    if (options.assignTarget && path === `/api/issues/${target.id}/complete`) {
      const body = req.postDataJSON() as { idempotencyKey: string; expectedVersion: number };
      state.completeKeys.push(body.idempotencyKey);
      if (state.committed.has(body.idempotencyKey))
        return json(state.committed.get(body.idempotencyKey));
      if (body.expectedVersion !== target.version)
        return json({ error: 'stale_version', currentVersion: target.version }, 409);
      target.version += 1;
      target.status = 'done';
      state.completions += 1;
      const result = { issue: { ...target } };
      state.committed.set(body.idempotencyKey, result);
      const lose = state.loseNextCompleteResponse;
      state.loseNextCompleteResponse = '';
      return committedResponse(result, lose);
    }
    if (options.assignTarget && path === `/api/issues/${target.id}/priority`) {
      const body = req.postDataJSON() as {
        idempotencyKey: string;
        expectedVersion: number;
        priority: string;
      };
      state.priorityKeys.push(body.idempotencyKey);
      if (state.committed.has(body.idempotencyKey))
        return json(state.committed.get(body.idempotencyKey));
      if (body.expectedVersion !== target.version)
        return json({ error: 'stale_version', currentVersion: target.version }, 409);
      target.version += 1;
      target.priority = body.priority;
      state.priorityEffects += 1;
      const result = { issue: { ...target } };
      state.committed.set(body.idempotencyKey, result);
      const lose = state.loseNextPriorityResponse;
      state.loseNextPriorityResponse = '';
      return committedResponse(result, lose);
    }
    // Reopen (Done → Backlog) and authorize (Backlog → Todo) moves.
    if (options.assignTarget && path === `/api/issues/${target.id}/move`) {
      const body = req.postDataJSON() as {
        idempotencyKey: string;
        expectedVersion: number;
        status: string;
      };
      if (state.committed.has(body.idempotencyKey))
        return json(state.committed.get(body.idempotencyKey));
      if (body.expectedVersion !== target.version)
        return json({ error: 'stale_version', currentVersion: target.version }, 409);
      target.version += 1;
      target.status = body.status;
      const result = { issue: { ...target } };
      state.committed.set(body.idempotencyKey, result);
      return json(result);
    }
    if (options.assignTarget && path === `/api/issues/${target.id}`) return json({ issue: target });
    if (options.assignTarget && path === `/api/issues/${target.id}/run`)
      return json({
        run: target.activeRun
          ? { id: 'run2', state: 'running', progress: 10, message: 'Starting fixture' }
          : null,
      });
    if (path === `/api/issues/${issue.id}`) return json({ issue });
    if (path === `/api/issues/${issue.id}/run`)
      return json({
        run: issue.activeRun
          ? { id: 'run1', state: 'running', progress: 50, message: 'Building fixture' }
          : null,
      });
    if (path === '/api/projects/WEB/board')
      return json({
        project,
        profiles: [{ id: 'fake', name: 'Demo specialist' }],
        issues,
      });
    if (path === '/api/artifacts')
      return json({
        artifacts: targetArtifact.revisions.length ? [artifact, targetArtifact] : [artifact],
      });
    if (path === '/api/decisions') return json({ decisions: [] });
    if (path === '/api/agents') return json({ definitions: [], requests: [], agents: [] });
    if (path === '/api/conversations')
      return json({
        coordinator: { name: 'Shorekeeper', online: false },
        primaryId: 'primary',
        threads: [{ id: 'primary', kind: 'primary', title: 'Primary conversation', messages: [] }],
      });
    if (path.startsWith('/api/revisions/'))
      return route.fulfill({ body: '# Mock report\n\nFirst draft' });
    if (path === `/api/issues/${issue.id}/reviews` && req.method() === 'POST') {
      const body = req.postDataJSON() as {
        idempotencyKey: string;
        expectedVersion: number;
        verdict: string;
        feedback: string;
      };
      state.reviewKeys.push(body.idempotencyKey);
      if (state.committed.has(body.idempotencyKey))
        return json(state.committed.get(body.idempotencyKey));
      if (body.expectedVersion !== issue.version)
        return json({ error: 'stale_version', currentVersion: issue.version }, 409);
      issue.version += 1;
      revision.verdict = body.verdict;
      revision.reviews.push({
        id: 'rv' + issue.version,
        revisionId: 'r1',
        verdict: body.verdict,
        feedback: body.feedback,
        createdAt: '2026-01-01T00:00:00Z',
        author: 'Zaroc',
      });
      const result = { issue: { ...issue } };
      state.committed.set(body.idempotencyKey, result);
      const lose = state.loseNextReviewResponse;
      state.loseNextReviewResponse = '';
      return committedResponse(result, lose);
    }
    return json({ error: 'not_found' }, 404);
  });
  return state;
}

test(
  'local API loading and startup failure show no false empty state, then Retry recovers',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await mockApi(page);
    api.delayMs = 1200;
    await page.goto('http://localhost:5173/');
    await expect(page.getByRole('status').filter({ hasText: /Loading/ })).toBeVisible();
    await expect(page.getByText('No artifacts yet.')).toHaveCount(0);
    await expect(page.getByText('You’re all caught up.')).toHaveCount(0);

    api.delayMs = 0;
    api.up = false;
    await page.goto('about:blank');
    await page.goto('http://localhost:5173/#Project/WEB');
    await expect(page.getByRole('alert')).toContainText(/network|reach/i);
    await expect(page.getByText('Local API · API unreachable')).toBeVisible();
    await expect(page.getByText('No artifacts yet.')).toHaveCount(0);
    await expect(page.getByText('You’re all caught up.')).toHaveCount(0);
    await btn(page, 'Inbox, 0 pending').click();
    await expect(page.getByRole('dialog')).not.toContainText('You’re all caught up.');
    await page.keyboard.press('Escape');

    api.up = true;
    api.delayMs = 600;
    await btn(page, 'Retry').click();
    await expect(page.getByRole('button', { name: /Retry/ })).toBeDisabled();
    await expect(page.getByRole('alert')).toHaveCount(0);
    await expect(page.getByRole('region', { name: 'In review' })).toContainText('Mock report issue');
  },
);

for (const lose of ['abort', 'truncated'] as const) {
  test(
    `a review whose response was lost (${lose}) retries the same intent instead of reporting a conflict`,
    { tag: '@mock-api' },
    async ({ page }, info) => {
      test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
      const rejections: string[] = [];
      page.on('pageerror', (err) => rejections.push(String(err)));
      const api = await mockApi(page);
      await page.goto('http://localhost:5173/');
      await btn(page, /Mock report/).click();
      const dialog = page.getByRole('dialog');
      await expect(dialog).toContainText('First draft');

      await btn(page, 'Reject').click();
      await page.getByLabel('Revision feedback').fill('Wrong market data');
      api.loseNextReviewResponse = lose;
      await btn(page, 'Reject revision').click();
      await expect(dialog.getByRole('alert')).toBeVisible();
      // The owner's feedback survives the failed request.
      await expect(page.getByLabel('Revision feedback')).toHaveValue('Wrong market data');

      // Retrying is an explicit owner action; nothing repeats the write automatically.
      expect(api.reviewKeys).toHaveLength(1);
      await btn(page, 'Reject revision').click();
      await expect(page.getByRole('status')).toContainText('Revision rejected.');
      await expect(dialog).not.toContainText('changed elsewhere');
      await expect(dialog).toContainText('Rejected');
      expect(api.reviewKeys).toHaveLength(2);
      expect(new Set(api.reviewKeys).size).toBe(1);
      expect(rejections).toEqual([]);
    },
  );
}

test(
  'a workspace refresh failing after a run finishes keeps polling and recovers',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const errors: string[] = [];
    page.on('pageerror', (err) => errors.push(String(err)));
    await page.addInitScript(() => {
      const w = window as unknown as { rejections: string[] };
      w.rejections = [];
      window.addEventListener('unhandledrejection', (e) => w.rejections.push(String(e.reason)));
    });
    const api = await mockApi(page);
    api.issue.status = 'in_progress';
    api.issue.activeRun = true;
    await page.goto('http://localhost:5173/#Project/WEB');
    const card = btn(page, /Mock report issue/);
    await expect(page.getByRole('region', { name: 'In progress' })).toContainText('Mock report issue');
    await expect(card).toContainText(/Building fixture|50%/);

    // The run finishes while the API restarts: the follow-up workspace loads fail twice.
    api.failWorkspaceLoads = 2;
    api.issue.status = 'in_review';
    api.issue.activeRun = false;
    await expect.poll(() => api.failedWorkspaceLoads, { timeout: 5000 }).toBe(2);
    // Polling keeps going and the next refresh lands the finished run.
    await expect(page.getByRole('region', { name: 'In review' })).toContainText('Mock report issue', {
      timeout: 5000,
    });
    expect(
      await page.evaluate(() => (window as unknown as { rejections: string[] }).rejections),
    ).toEqual([]);
    expect(errors).toEqual([]);
  },
);

test(
  'a lost create response survives a background polling refresh without a duplicate issue',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await mockApi(page);
    api.issue.status = 'in_progress';
    api.issue.activeRun = true;
    await page.goto('http://localhost:5173/#Project/WEB');
    await expect(page.getByRole('region', { name: 'In progress' })).toContainText('Mock report issue');

    await btn(page, 'New issue').click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Title').fill('Lost create');
    api.loseNextCreateResponse = 'abort';
    await btn(page, 'Create issue').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    expect(api.createdTitles).toEqual(['Lost create']);

    // The other run finishes, so real Workspace polling reloads the bumped project version.
    const loadsBefore = api.workspaceLoads;
    api.issue.status = 'in_review';
    api.issue.activeRun = false;
    await expect.poll(() => api.workspaceLoads, { timeout: 5000 }).toBeGreaterThan(loadsBefore);

    // Resubmitting the unchanged form replays the original creation instead of repeating it.
    await btn(page, 'Create issue').click();
    await expect(dialog.getByRole('heading', { name: 'Lost create' })).toBeVisible();
    expect(api.createdTitles).toEqual(['Lost create']);
    expect(api.createKeys).toHaveLength(2);
    expect(new Set(api.createKeys).size).toBe(1);
  },
);

test(
  'edited creation input is a new intent and a conflict retires the pending one',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await mockApi(page);
    await page.goto('http://localhost:5173/#Project/WEB');
    await expect(page.getByRole('region', { name: 'In review' })).toContainText('Mock report issue');

    await btn(page, 'New issue').click();
    const dialog = page.getByRole('dialog');
    const title = dialog.getByLabel('Title');
    await title.fill('First idea');
    api.loseNextCreateResponse = 'abort';
    await btn(page, 'Create issue').click();
    await expect(dialog.getByRole('alert')).toBeVisible();

    // Edited input gets a new key; its stale project version fails closed.
    await title.fill('Second idea');
    await btn(page, 'Create issue').click();
    await expect(dialog.getByRole('alert')).toContainText('changed elsewhere');
    expect(api.createKeys).toHaveLength(2);
    expect(api.createKeys[1]).not.toBe(api.createKeys[0]);

    // The conflict ended that intent: the next explicit submit is fresh and succeeds.
    await btn(page, 'Create issue').click();
    await expect(dialog.getByRole('heading', { name: 'Second idea' })).toBeVisible();
    expect(new Set(api.createKeys).size).toBe(3);
    expect(api.createdTitles).toEqual(['First idea', 'Second idea']);
  },
);

test(
  'a reconciled lost assignment does not swallow a later attempt with the same profile',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await mockApi(page, { assignTarget: true });
    api.issue.status = 'in_progress';
    api.issue.activeRun = true;
    await page.goto('http://localhost:5173/#Project/WEB');
    await expect(page.getByRole('region', { name: 'Todo' })).toContainText('Assign target');

    // The assignment commits and starts a run, but its response is lost.
    await btn(page, /Assign target/).click();
    const dialog = page.getByRole('dialog');
    api.loseNextAssignResponse = 'abort';
    await btn(page, 'Assign Demo specialist and start run').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    expect(api.runsStarted).toBe(1);

    // That run finishes, then another run finishes and background polling reconciles both.
    api.finishTargetRun();
    const loadsBefore = api.workspaceLoads;
    api.issue.status = 'in_review';
    api.issue.activeRun = false;
    await expect.poll(() => api.workspaceLoads, { timeout: 5000 }).toBeGreaterThan(loadsBefore);
    await expect(dialog).toContainText('v1 · Pending');

    await btn(page, 'Reject').click();
    await page.getByLabel('Revision feedback').fill('Wrong sources');
    await btn(page, 'Reject revision').click();
    await expect(page.getByRole('status')).toContainText('Revision rejected.');

    // A new attempt with the same profile is a new intent, and it starts a new run.
    api.loseNextAssignResponse = 'abort';
    await btn(page, 'Start another attempt').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    expect(api.assignKeys).toHaveLength(2);
    expect(api.assignKeys[1]).not.toBe(api.assignKeys[0]);
    expect(api.runsStarted).toBe(2);

    // Retrying that unresolved attempt unchanged replays it instead of starting a third run.
    await btn(page, 'Start another attempt').click();
    await expect(page.getByRole('status').filter({ hasText: 'Assigned' })).toContainText(
      'Fixture run started.',
    );
    await expect(page.getByRole('region', { name: 'In progress' })).toContainText('Assign target');
    expect(api.assignKeys).toHaveLength(3);
    expect(api.assignKeys[2]).toBe(api.assignKeys[1]);
    expect(api.runsStarted).toBe(2);
  },
);

test(
  'a reconciled lost completion does not swallow completing a reopened later cycle',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await mockApi(page, { assignTarget: true });
    api.finishTargetRun();
    api.issue.status = 'in_progress';
    api.issue.activeRun = true;
    await page.goto('http://localhost:5173/#Project/WEB');
    const card = btn(page, /Assign target/);
    const done = page.getByRole('region', { name: 'Done' });
    const dialog = page.getByRole('dialog');
    const toast = page.getByRole('status').filter({ hasText: /\./ }).last();

    await card.click();
    await btn(page, 'Accept revision').click();
    await expect(toast).toContainText('Revision accepted.');

    // Completion commits, but its response is lost.
    api.loseNextCompleteResponse = 'abort';
    await btn(page, 'Complete issue').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    expect(api.completions).toBe(1);

    // Another run finishes and background polling shows the issue Done.
    api.issue.status = 'in_review';
    api.issue.activeRun = false;
    await expect(done).toContainText('Assign target', { timeout: 5000 });
    await page.keyboard.press('Escape');

    // The owner reopens it, runs a new attempt and accepts the new revision.
    await page.getByLabel('Move WEB-2').selectOption('Backlog');
    await expect(page.getByRole('region', { name: 'Backlog' })).toContainText('Assign target');
    await page.getByLabel('Move WEB-2').selectOption('Todo');
    await expect(page.getByRole('region', { name: 'Todo' })).toContainText('Assign target');
    await card.click();
    await btn(page, 'Assign Demo specialist and start run').click();
    await expect(page.getByRole('region', { name: 'In progress' })).toContainText('Assign target');
    api.finishTargetRun();
    await expect(dialog).toContainText('v2 · Pending', { timeout: 5000 });
    await btn(page, 'Accept revision').click();
    await expect(toast).toContainText('Revision accepted.');

    // Completing the new cycle is a new intent, even though its owner input is identical.
    api.loseNextCompleteResponse = 'abort';
    await btn(page, 'Complete issue').click();
    await expect.poll(() => api.completeKeys.length).toBe(2);
    expect(api.completeKeys[1]).not.toBe(api.completeKeys[0]);
    expect(api.completions).toBe(2);
    await expect(dialog.getByRole('alert')).toBeVisible();

    // Retrying that unresolved completion unchanged replays it.
    await btn(page, 'Complete issue').click();
    await expect(toast).toContainText('Issue completed.');
    await expect(done).toContainText('Assign target');
    expect(api.completeKeys).toHaveLength(3);
    expect(api.completeKeys[2]).toBe(api.completeKeys[1]);
    expect(api.completions).toBe(2);
  },
);

// Both issues run, so background polling refreshes the workspace as each run finishes.
async function openRunningPriorityTarget(page: Page) {
  const api = await mockApi(page, { assignTarget: true });
  api.issue.status = 'in_progress';
  api.issue.activeRun = true;
  Object.assign(api.target, {
    status: 'in_progress',
    activeRun: true,
    priority: 'low',
    assignee: { id: 'fake', name: 'Demo specialist' },
  });
  await page.goto('http://localhost:5173/#Project/WEB');
  await btn(page, /Assign target/).click();
  return { api, dialog: page.getByRole('dialog'), priority: page.getByLabel('Priority') };
}

test(
  'a lost priority change confirmed by refresh does not swallow choosing it again later',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const { api, dialog, priority } = await openRunningPriorityTarget(page);
    await expect(priority).toHaveValue('Low');

    // Low → High commits, but its response is lost.
    api.loseNextPriorityResponse = 'abort';
    await priority.selectOption('High');
    await expect(dialog.getByRole('alert')).toBeVisible();
    expect(api.priorityEffects).toBe(1);

    // The other run finishes and background reconciliation confirms High.
    let loadsBefore = api.workspaceLoads;
    api.issue.activeRun = false;
    api.issue.status = 'in_review';
    await expect.poll(() => api.workspaceLoads, { timeout: 5000 }).toBeGreaterThan(loadsBefore);
    await expect(priority).toHaveValue('High');

    // Another tab sets Low; the target's run finishes and a later refresh shows Low.
    api.target.priority = 'low';
    api.target.version += 1;
    loadsBefore = api.workspaceLoads;
    api.target.activeRun = false;
    await expect.poll(() => api.workspaceLoads, { timeout: 5000 }).toBeGreaterThan(loadsBefore);
    await expect(priority).toHaveValue('Low');

    // Choosing High again is a new intent that changes the issue now.
    await priority.selectOption('High');
    await expect.poll(() => api.priorityKeys.length).toBe(2);
    expect(api.priorityKeys[1]).not.toBe(api.priorityKeys[0]);
    expect(api.priorityEffects).toBe(2);
    expect(api.target.priority).toBe('high');
    await expect(priority).toHaveValue('High');
    await expect(dialog.getByRole('alert')).toHaveCount(0);
  },
);

test(
  'an unresolved priority retry keeps its original command across a metadata-only refresh',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const { api, dialog, priority } = await openRunningPriorityTarget(page);
    await expect(priority).toHaveValue('Low');

    // Low → High fails without a response, so its outcome stays unknown to the browser.
    let lostKey = '';
    await page.route(
      '**/api/issues/*/priority',
      (route) => {
        lostKey = (route.request().postDataJSON() as { idempotencyKey: string }).idempotencyKey;
        return route.abort('connectionreset');
      },
      { times: 1 },
    );
    await priority.selectOption('High');
    await expect(dialog.getByRole('alert')).toBeVisible();
    expect(lostKey).not.toBe('');
    expect(api.priorityEffects).toBe(0);

    // An unrelated run finishes, so a metadata-only refresh lands without confirming High.
    const loadsBefore = api.workspaceLoads;
    api.issue.activeRun = false;
    api.issue.status = 'in_review';
    await expect.poll(() => api.workspaceLoads, { timeout: 5000 }).toBeGreaterThan(loadsBefore);
    expect(api.target.priority).toBe('low');
    expect(api.priorityKeys).toEqual([]);

    // Retrying unchanged resends the original command with its original key.
    await priority.selectOption('High');
    await expect.poll(() => api.priorityKeys.length).toBe(1);
    expect(api.priorityKeys[0]).toBe(lostKey);
    expect(api.priorityEffects).toBe(1);
    expect(api.target.priority).toBe('high');
    await expect(priority).toHaveValue('High');
    await expect(dialog.getByRole('alert')).toHaveCount(0);
  },
);

// Project tabs, scoped to the page so navigation entries with the same name never match.
const tab = (page: Page, name: string) =>
  page.getByRole('main').getByRole('button', { name, exact: true });

// Stateful synthetic planning API following apps/server/src/{projects,epics}.rs. Receipts replay
// the original result for the same operation, target and idempotency key; versions fail closed.
type PlanProject = {
  id: string;
  key: string;
  name: string;
  description: string;
  archivedAt: string | null;
  version: number;
};
type PlanEpic = {
  id: string;
  projectKey: string;
  title: string;
  description: string;
  position: number;
  version: number;
};
type PlanIssue = {
  id: string;
  key: string;
  projectKey: string;
  number: number;
  title: string;
  description: string;
  acceptanceCriteria: string;
  scopeId: string;
  status: string;
  priority: string;
  position: number;
  parentId: string | null;
  storedEpicId: string | null;
  assignee: null;
  blockedReason: null;
  activeRun: boolean;
  version: number;
  /** Explicit same-project prerequisites; omitted means none. */
  dependencyIds?: string[];
};

async function planningApi(page: Page) {
  const projects: PlanProject[] = [];
  const epics: PlanEpic[] = [];
  const issues: PlanIssue[] = [];
  const receipts = new Map<string, { request: string; body: unknown }>();
  const state = {
    projects,
    epics,
    issues,
    writes: [] as { path: string; body: Record<string, unknown> }[],
    // Operations whose next committed response is lost on the way back.
    lose: new Set<string>(),
    // Completed workspace project-list reads, so tests can wait for a background refresh.
    projectLoads: 0,
  };
  let seq = 0;
  const issueDoc = (i: PlanIssue) => {
    const root = i.parentId ? issues.find((r) => r.id === i.parentId) : i;
    const e = epics.find((x) => x.id === root?.storedEpicId);
    const { storedEpicId: _stored, ...rest } = i;
    return {
      ...rest,
      dependencyIds: [...(i.dependencyIds ?? [])].sort(),
      childIds: issues.filter((c) => c.parentId === i.id).map((c) => c.id),
      epicId: e?.id ?? null,
      epic: e ? { id: e.id, title: e.title } : null,
    };
  };
  const projectEpics = (key: string) =>
    epics.filter((e) => e.projectKey === key).sort((a, b) => a.position - b.position);
  const invalid: [number, unknown] = [400, { error: 'invalid_input' }];

  await page.context().route('**/*', async (route) => {
    const req = route.request();
    const url = new URL(req.url());
    if (url.origin !== 'http://localhost:5173') throw Error('Unexpected request ' + url);
    const path = url.pathname;
    if (!path.startsWith('/api/')) {
      return route.fulfill({ path: resolve('build', path.slice(1) || 'index.html') });
    }
    const json = (body: unknown, status = 200) => route.fulfill({ status, json: body });
    if (path === '/api/ready') return route.fulfill({ body: 'ready' });
    if (path === '/api/auth/session')
      return json({
        mode: 'local_test_stub',
        authenticated: true,
        setupRequired: false,
        actor: { id: 'owner', name: 'Owner' },
      });
    if (req.method() === 'GET') {
      if (path === '/api/projects') {
        const all = url.search === '?includeArchived=true';
        if (url.search && !all) return json({ error: 'invalid_input' }, 400);
        state.projectLoads += 1;
        return json({ projects: projects.filter((p) => all || !p.archivedAt) });
      }
      const board = path.match(/^\/api\/projects\/([^/]+)\/board$/);
      if (board) {
        const p = projects.find((x) => x.key === board[1]);
        if (!p) return json({ error: 'not_found' }, 404);
        return json({
          project: p,
          profiles: [{ id: 'fake', name: 'Demo specialist' }],
          epics: projectEpics(p.key),
          issues: issues.filter((i) => i.projectKey === p.key).map(issueDoc),
        });
      }
      const one = path.match(/^\/api\/issues\/([^/]+)$/);
      if (one) {
        const i = issues.find((x) => x.id === one[1]);
        return i ? json(issueDoc(i)) : json({ error: 'not_found' }, 404);
      }
      if (/^\/api\/issues\/[^/]+\/run$/.test(path)) return json({ run: null });
      if (path === '/api/artifacts') return json({ artifacts: [] });
      if (path === '/api/decisions') return json({ decisions: [] });
      if (path === '/api/agents') return json({ definitions: [], requests: [], agents: [] });
      if (path === '/api/conversations')
        return json({
          coordinator: { name: 'Shorekeeper', online: false },
          primaryId: 'primary',
          threads: [{ id: 'primary', kind: 'primary', title: 'Primary', messages: [] }],
        });
      return json({ error: 'not_found' }, 404);
    }

    const raw = req.postDataJSON() as Record<string, unknown>;
    state.writes.push({ path, body: raw });
    const { idempotencyKey, expectedVersion, ...body } = raw;
    if (typeof idempotencyKey !== 'string' || typeof expectedVersion !== 'number')
      return json({ error: 'invalid_input' }, 400);
    const receiptKey = path + ' ' + idempotencyKey;
    const request = JSON.stringify(raw);
    const prior = receipts.get(receiptKey);
    if (prior) {
      if (prior.request !== request) return json({ error: 'idempotency_conflict' }, 409);
      return json(prior.body);
    }
    const stale = (actual: number): [number, unknown] | null =>
      actual === expectedVersion ? null : [409, { error: 'stale_version', currentVersion: actual }];
    const keys = Object.keys(body).sort().join(',');
    const run = (): [number, unknown] => {
      if (path === '/api/projects') {
        if (expectedVersion !== 0) return invalid;
        if (!['description,key,name', 'key,name'].includes(keys)) return invalid;
        const key = String(body.key);
        if (!/^[A-Z][A-Z0-9]{0,9}$/.test(key) || !String(body.name).trim()) return invalid;
        if (projects.some((p) => p.key === key)) return [409, { error: 'duplicate_project_key' }];
        const p = {
          id: 'proj-' + ++seq,
          key,
          name: String(body.name).trim(),
          description: String(body.description ?? ''),
          archivedAt: null,
          version: 1,
        };
        projects.push(p);
        return [200, { project: { ...p } }];
      }
      const proj = path.match(/^\/api\/projects\/([^/]+)\/(update|archive|restore|epics|issues)$/);
      if (proj) {
        const p = projects.find((x) => x.key === proj[1]);
        if (!p) return [404, { error: 'not_found' }];
        const conflict = stale(p.version);
        if (conflict) return conflict;
        const action = proj[2];
        if (action === 'restore') {
          if (keys) return invalid;
          if (!p.archivedAt) return [409, { error: 'invalid_transition' }];
          p.archivedAt = null;
          p.version += 1;
          return [200, { project: { ...p } }];
        }
        if (p.archivedAt) return [409, { error: 'archived_project' }];
        if (action === 'update') {
          if (keys !== 'description,name') return invalid;
          p.name = String(body.name).trim();
          p.description = String(body.description);
          p.version += 1;
          return [200, { project: { ...p } }];
        }
        if (action === 'archive') {
          if (keys) return invalid;
          p.archivedAt = '2026-12-16T00:00:00Z';
          p.version += 1;
          return [200, { project: { ...p } }];
        }
        if (action === 'epics') {
          if (!['description,title', 'title'].includes(keys)) return invalid;
          p.version += 1;
          const e = {
            id: 'epic-' + ++seq,
            projectKey: p.key,
            title: String(body.title).trim(),
            description: String(body.description ?? ''),
            position: Math.max(0, ...projectEpics(p.key).map((x) => x.position)) + 1,
            version: 1,
          };
          epics.push(e);
          return [200, { epic: { ...e }, project: { ...p } }];
        }
        // Issue creation: a child derives its root's epic and cannot name another.
        const parentId = (body.parentId as string | null) ?? null;
        const parent = parentId ? issues.find((i) => i.id === parentId) : undefined;
        if (parentId && (!parent || parent.parentId)) return invalid;
        const epicId = body.epicId as string | null | undefined;
        if (parent && epicId !== undefined && epicId !== parent.storedEpicId) return invalid;
        if (!parent && epicId && !epics.some((e) => e.id === epicId && e.projectKey === p.key))
          return invalid;
        p.version += 1;
        const number = issues.filter((i) => i.projectKey === p.key).length + 1;
        const created: PlanIssue = {
          id: 'iss-' + ++seq,
          key: p.key + '-' + number,
          projectKey: p.key,
          number,
          title: String(body.title),
          description: String(body.description ?? ''),
          acceptanceCriteria: String(body.acceptanceCriteria ?? ''),
          scopeId: 'scope-' + seq,
          status: 'backlog',
          priority: String(body.priority ?? 'none'),
          position: number,
          parentId,
          storedEpicId: parent ? null : (epicId ?? null),
          assignee: null,
          blockedReason: null,
          activeRun: false,
          version: 1,
        };
        issues.push(created);
        return [200, { issue: issueDoc(created) }];
      }
      const epic = path.match(/^\/api\/epics\/([^/]+)\/(update|delete)$/);
      if (epic) {
        const e = epics.find((x) => x.id === epic[1]);
        if (!e) return [404, { error: 'not_found' }];
        const conflict = stale(e.version);
        if (conflict) return conflict;
        if (epic[2] === 'update') {
          if (keys !== 'description,title') return invalid;
          e.title = String(body.title).trim();
          e.description = String(body.description);
          e.version += 1;
          return [200, { epic: { ...e } }];
        }
        if (keys) return invalid;
        if (issues.some((i) => i.storedEpicId === e.id)) return [409, { error: 'epic_not_empty' }];
        epics.splice(epics.indexOf(e), 1);
        return [200, { deletedEpicId: e.id, version: e.version + 1 }];
      }
      const membership = path.match(/^\/api\/issues\/([^/]+)\/epic$/);
      if (membership) {
        const i = issues.find((x) => x.id === membership[1]);
        if (!i) return [404, { error: 'not_found' }];
        if (keys !== 'epicId' || i.parentId) return invalid;
        const conflict = stale(i.version);
        if (conflict) return conflict;
        const next = body.epicId as string | null;
        if (next && !epics.some((e) => e.id === next && e.projectKey === i.projectKey)) return invalid;
        i.storedEpicId = next;
        i.version += 1;
        const kids = issues.filter((c) => c.parentId === i.id);
        for (const c of kids) c.version += 1;
        return [200, { issue: issueDoc(i), affectedIssues: kids.map(issueDoc) }];
      }
      // Scope updates and prerequisites, following apps/server/src/scopes.rs.
      const scoped = path.match(/^\/api\/issues\/([^/]+)\/(update|dependencies)$/);
      if (scoped) {
        const i = issues.find((x) => x.id === scoped[1]);
        if (!i) return [404, { error: 'not_found' }];
        const isUpdate = scoped[2] === 'update';
        if (
          keys !==
          (isUpdate ? 'acceptanceCriteria,description,scopeId,title' : 'requiresIssueIds,scopeId')
        )
          return invalid;
        const conflict = stale(i.version);
        if (conflict) return conflict;
        if (projects.find((p) => p.key === i.projectKey)?.archivedAt)
          return [409, { error: 'archived_project' }];
        if (i.activeRun) return [409, { error: 'active_run' }];
        if (body.scopeId !== i.scopeId) return [409, { error: 'stale_scope' }];
        if (isUpdate) {
          const title = String(body.title).trim();
          if (!title || [...title].length > 200) return invalid;
          const material =
            title !== i.title ||
            body.description !== i.description ||
            body.acceptanceCriteria !== i.acceptanceCriteria;
          if (material) {
            Object.assign(i, {
              title,
              description: String(body.description),
              acceptanceCriteria: String(body.acceptanceCriteria),
              scopeId: 'scope-' + ++seq,
            });
          }
        } else {
          const ids = body.requiresIssueIds as string[];
          if (new Set(ids).size !== ids.length || ids.includes(i.id)) return invalid;
          if (!ids.every((id) => issues.some((x) => x.id === id && x.projectKey === i.projectKey)))
            return invalid;
          // Explicit prerequisites plus implicit parent -> child edges must stay acyclic.
          const next = (id: string) => [
            ...(id === i.id ? [] : (issues.find((x) => x.id === id)?.dependencyIds ?? [])),
            ...issues.filter((c) => c.parentId === id).map((c) => c.id),
          ];
          const seen = new Set<string>();
          const queue = [...ids];
          while (queue.length) {
            const id = queue.shift()!;
            if (id === i.id) return [409, { error: 'dependency_cycle' }];
            if (seen.has(id)) continue;
            seen.add(id);
            queue.push(...next(id));
          }
          i.dependencyIds = [...ids];
        }
        i.status = 'backlog';
        i.version += 1;
        return [200, { issue: issueDoc(i) }];
      }
      return [404, { error: 'not_found' }];
    };
    const [status, result] = run();
    if (status !== 200) return json(result, status);
    receipts.set(receiptKey, { request, body: result });
    if (state.lose.delete(path)) return route.abort('connectionreset');
    return json(result);
  });
  return state;
}

test(
  'owner manages projects, epics and root membership against the persistent API',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    await page.goto('http://localhost:5173/#Projects');
    await expect(page.getByText('No projects yet.')).toBeVisible();

    // Create a project with no agents or coordinator; the exact server body is sent.
    await btn(page, 'New project').click();
    await page.getByLabel('Name').fill('Operations');
    await page.getByLabel('Project key').fill('OPS');
    await page.getByLabel('Description').fill('Household operations');
    await btn(page, 'Create project').click();
    await expect(page.getByRole('heading', { name: 'Operations', exact: true })).toBeVisible();
    expect(api.writes[0]).toMatchObject({
      path: '/api/projects',
      body: {
        expectedVersion: 0,
        key: 'OPS',
        name: 'Operations',
        description: 'Household operations',
      },
    });
    expect(Object.keys(api.writes[0].body).sort()).toEqual([
      'description',
      'expectedVersion',
      'idempotencyKey',
      'key',
      'name',
    ]);

    // A duplicate key is rejected by the server and reported without local insertion.
    await open(page, 'All projects');
    await btn(page, 'New project').click();
    await page.getByLabel('Name').fill('Other');
    await page.getByLabel('Project key').fill('OPS');
    await btn(page, 'Create project').click();
    await expect(page.getByRole('dialog').getByRole('alert')).toContainText('already uses');
    await btn(page, 'Close panel').click();
    expect(api.projects).toHaveLength(1);

    // Edit project details from Settings.
    await btn(page, /Open board/).click();
    await tab(page, 'Settings').click();
    await page.getByLabel('Project name').fill('Operations hub');
    await btn(page, 'Save project').click();
    await expect(page.getByRole('heading', { name: 'Operations hub', exact: true })).toBeVisible();
    expect(api.writes.at(-1)).toMatchObject({
      path: '/api/projects/OPS/update',
      body: { expectedVersion: 1, name: 'Operations hub', description: 'Household operations' },
    });

    // Create an epic before any issues exist.
    await tab(page, 'Epics').click();
    await expect(page.getByText('No epics yet.')).toBeVisible();
    await btn(page, 'New epic').click();
    await page.getByLabel('Title').fill('Launch');
    await btn(page, 'Create epic').click();
    await expect(btn(page, /^Launch/)).toBeVisible();
    expect(api.writes.at(-1)).toMatchObject({
      path: '/api/projects/OPS/epics',
      body: { expectedVersion: 2, title: 'Launch' },
    });
    const epicId = api.epics[0].id;

    // Root issue created in the epic; its subissue inherits the effective epic.
    await btn(page, 'New issue').click();
    await page.getByLabel('Title').fill('Plan launch');
    await page.getByLabel('Epic').selectOption({ label: 'Launch' });
    await btn(page, 'Create issue').click();
    const dialog = page.getByRole('dialog');
    await expect(dialog.getByLabel('Epic')).toHaveValue(epicId);
    expect(api.writes.at(-1)?.body).toMatchObject({ epicId, expectedVersion: 3 });
    await btn(page, 'Add subissue').click();
    await expect(dialog.getByLabel('Epic')).toHaveCount(0);
    await page.getByLabel('Title').fill('Book venue');
    await btn(page, 'Create subissue').click();
    await expect(dialog).toContainText('Launch · inherited from OPS-1');
    expect(api.writes.at(-1)?.body.epicId).toBeUndefined();

    // Renaming keeps membership by stable ID.
    await btn(page, 'Close panel').click();
    await tab(page, 'Epics').click();
    await btn(page, 'Rename Launch').click();
    await page.getByLabel('Title').fill('Launch week');
    await btn(page, 'Save epic').click();
    await expect(btn(page, /^Launch week/)).toContainText('0/1 complete');
    expect(api.writes.at(-1)).toMatchObject({
      path: `/api/epics/${epicId}/update`,
      body: { expectedVersion: 1, title: 'Launch week', description: '' },
    });

    // Filtering by the epic shows the root and its inherited child.
    await btn(page, /^Launch week/).click();
    await expect(page.getByLabel('Epic')).toHaveValue(epicId);
    await expect(btn(page, /Plan launch/)).toBeVisible();
    // Switching tabs clears filter values but keeps the filter panel open.
    await tab(page, 'List').click();
    await page.getByLabel('Epic').selectOption({ label: 'Launch week' });
    // The list groups like the board: the inherited child sits under its matching parent.
    await expect(btn(page, /OPS-2/)).toHaveCount(0);
    await btn(page, /0\/1 subissues/).click();
    await expect(btn(page, /OPS-2/)).toBeVisible();

    // A nonempty epic cannot be deleted.
    await tab(page, 'Epics').click();
    await btn(page, 'Delete Launch week').click();
    await expect(page.getByRole('alert')).toContainText('still has issues');
    expect(api.epics).toHaveLength(1);

    // Unassign the root; the child's inherited epic follows.
    await tab(page, 'Board').click();
    await btn(page, /Plan launch/).click();
    await dialog.getByLabel('Epic').selectOption('');
    await expect.poll(() => api.writes.at(-1)?.path).toBe(`/api/issues/${api.issues[0].id}/epic`);
    // Subissue creation consumes the project's version, not the root's.
    expect(api.writes.at(-1)?.body).toMatchObject({ epicId: null, expectedVersion: 1 });
    await expect(dialog.getByLabel('Epic')).toHaveValue('');
    await dialog.getByRole('button', { name: /OPS-2/ }).click();
    await expect(dialog).toContainText('Book venue');
    await expect(dialog).not.toContainText('inherited from');
    await btn(page, 'Close panel').click();

    // Now the empty epic deletes with its own version.
    await tab(page, 'Epics').click();
    await btn(page, 'Delete Launch week').click();
    await expect(page.getByText('No epics yet.')).toBeVisible();
    expect(api.writes.at(-1)).toMatchObject({
      path: `/api/epics/${epicId}/delete`,
      body: { expectedVersion: 2 },
    });
    expect(Object.keys(api.writes.at(-1)!.body).sort()).toEqual(['expectedVersion', 'idempotencyKey']);

    // Archive removes the project from navigation but keeps it restorable; state survives reload.
    await tab(page, 'Settings').click();
    await btn(page, 'Archive project').click();
    await expect(page.getByText('This project is archived')).toBeVisible();
    await expect(btn(page, 'New issue')).toBeDisabled();
    await page.reload();
    await btn(page, 'Open navigation').click();
    await expect(page.locator('nav').getByRole('button', { name: 'Operations hub' })).toHaveCount(0);
    await page.locator('nav').getByRole('button', { name: 'All projects', exact: true }).click();
    const archived = page.getByRole('region', { name: 'Archived projects' });
    await expect(archived).toContainText('Operations hub');
    await btn(page, 'Restore Operations hub').click();
    await expect(archived).toHaveCount(0);
    await expect(page.locator('nav').getByRole('button', { name: 'Operations hub' })).toBeVisible();
    expect(api.projects[0]).toMatchObject({ archivedAt: null, name: 'Operations hub', version: 7 });
  },
);

test(
  'lost project and epic responses retry the original command instead of duplicating',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    await page.goto('http://localhost:5173/#Projects');
    await btn(page, 'New project').click();
    await page.getByLabel('Name').fill('Garden');
    await page.getByLabel('Project key').fill('GRD');
    api.lose.add('/api/projects');
    await btn(page, 'Create project').click();
    await expect(page.getByRole('dialog').getByRole('alert')).toBeVisible();
    // The owner's form survives; retry resends the same key and the server replays it.
    await expect(page.getByLabel('Name')).toHaveValue('Garden');
    await btn(page, 'Create project').click();
    await expect(page.getByRole('heading', { name: 'Garden', exact: true })).toBeVisible();
    expect(api.projects).toHaveLength(1);
    const creates = api.writes.filter((w) => w.path === '/api/projects');
    expect(creates).toHaveLength(2);
    expect(creates[1].body.idempotencyKey).toBe(creates[0].body.idempotencyKey);

    await tab(page, 'Epics').click();
    await btn(page, 'New epic').click();
    await page.getByLabel('Title').fill('Beds');
    api.lose.add('/api/projects/GRD/epics');
    await btn(page, 'Create epic').click();
    await expect(page.getByRole('dialog').getByRole('alert')).toBeVisible();
    await btn(page, 'Create epic').click();
    await expect(btn(page, /^Beds/)).toBeVisible();
    expect(api.epics).toHaveLength(1);
    const epicWrites = api.writes.filter((w) => w.path === '/api/projects/GRD/epics');
    expect(epicWrites.map((w) => w.body.expectedVersion)).toEqual([1, 1]);
    expect(epicWrites[1].body.idempotencyKey).toBe(epicWrites[0].body.idempotencyKey);
  },
);

test(
  'a lost epic create seen by a background refresh replays its original key instead of duplicating',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    // An unrelated active run makes the workspace poll and refresh in the background.
    api.issues[0].activeRun = true;
    await page.goto('http://localhost:5173/#Project/OPS/Epics');
    await btn(page, 'New epic').click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Title').fill('Beds');
    api.lose.add('/api/projects/OPS/epics');
    await btn(page, 'Create epic').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    expect(api.epics.filter((e) => e.title === 'Beds')).toHaveLength(1);

    // The run finishes; the refresh shows the committed epic while the form is still open.
    api.issues[0].activeRun = false;
    await expect(page.getByRole('main').getByRole('button', { name: /^Beds/ })).toBeVisible({
      timeout: 5000,
    });

    // Retrying the same form replays the original command; no second epic is created.
    await btn(page, 'Create epic').click();
    await expect(dialog).toHaveCount(0);
    const creates = api.writes.filter((w) => w.path === '/api/projects/OPS/epics');
    expect(creates).toHaveLength(2);
    expect(creates[1].body).toEqual(creates[0].body);
    expect(api.epics.filter((e) => e.title === 'Beds')).toHaveLength(1);

    // After deleting it, a new form with the same title is a new intent and creates again.
    await btn(page, 'Delete Beds').click();
    await expect(btn(page, /^Beds/)).toHaveCount(0);
    await btn(page, 'New epic').click();
    await dialog.getByLabel('Title').fill('Beds');
    await btn(page, 'Create epic').click();
    await expect(btn(page, /^Beds/)).toBeVisible();
    const again = api.writes.filter((w) => w.path === '/api/projects/OPS/epics');
    expect(again).toHaveLength(3);
    expect(again[2].body.idempotencyKey).not.toBe(again[0].body.idempotencyKey);
    expect(api.epics.filter((e) => e.title === 'Beds')).toHaveLength(1);
  },
);

function seedPlanning(api: Awaited<ReturnType<typeof planningApi>>) {
  api.projects.push({
    id: 'proj-ops',
    key: 'OPS',
    name: 'Operations',
    description: '',
    archivedAt: null,
    version: 1,
  });
  api.epics.push({
    id: 'epic-ops-1',
    projectKey: 'OPS',
    title: 'Launch',
    description: '',
    position: 1,
    version: 1,
  });
  api.issues.push({
    id: 'iss-ops-1',
    key: 'OPS-1',
    projectKey: 'OPS',
    number: 1,
    title: 'Plan launch',
    description: '',
    acceptanceCriteria: '',
    scopeId: 'scope-ops-1',
    status: 'backlog',
    priority: 'medium',
    position: 1,
    parentId: null,
    storedEpicId: null,
    assignee: null,
    blockedReason: null,
    activeRun: false,
    version: 1,
  });
}

// An unrelated successful write refreshes authoritative state without reloading the page,
// so in-memory pending intents survive and must reconcile against what the server shows.
async function reconcileVia(page: Page, key: string) {
  await page.evaluate(() => (location.hash = '#Projects'));
  await btn(page, 'New project').click();
  await page.getByLabel('Name').fill('Reconcile ' + key);
  await page.getByLabel('Project key').fill(key);
  await btn(page, 'Create project').click();
  await expect(page.getByRole('heading', { name: 'Reconcile ' + key, exact: true })).toBeVisible();
}

test(
  'a pending issue create keeps its Create issue button present and disabled',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    await page.route('**/api/projects/OPS/issues', async (route) => {
      await new Promise((r) => setTimeout(r, 400));
      await route.fallback();
    });
    await page.goto('http://localhost:5173/#Project/OPS');
    await btn(page, 'New issue').click();
    await page.getByLabel('Title').fill('Pending create');
    const create = btn(page, 'Create issue');
    await create.click();
    await expect(create).toBeDisabled();
    await create.click({ force: true, timeout: 300 }).catch(() => {});
    await expect(page.getByRole('dialog')).toContainText('Pending create');
    expect(api.writes.filter((w) => w.path === '/api/projects/OPS/issues')).toHaveLength(1);
  },
);

test(
  'a lost archive observed by refresh does not swallow archiving again after restore',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    await page.goto('http://localhost:5173/#Project/OPS/Settings');
    // Demo-only policy toggles are absent; the local API renders the versioned authority matrix.
    await expect(page.getByLabel(/Import issues assigned/)).toHaveCount(0);
    await expect(page.getByRole('heading', { name: 'Project permissions' })).toBeVisible();
    await expect(page.getByLabel('Git push')).toBeVisible();

    api.lose.add('/api/projects/OPS/archive');
    await btn(page, 'Archive project').click();
    await expect(page.getByRole('alert')).toBeVisible();
    expect(api.projects[0].archivedAt).not.toBeNull();

    await reconcileVia(page, 'RA');
    await page.evaluate(() => (location.hash = '#Project/OPS/Settings'));
    await expect(page.getByText('This project is archived')).toBeVisible();
    await btn(page, 'Restore project').first().click();
    await expect(btn(page, 'Archive project')).toBeVisible();

    // Archiving again is a new intent with a new key and the current version.
    await btn(page, 'Archive project').click();
    await expect(page.getByText('This project is archived')).toBeVisible();
    const archives = api.writes.filter((w) => w.path === '/api/projects/OPS/archive');
    expect(archives).toHaveLength(2);
    expect(archives[1].body.idempotencyKey).not.toBe(archives[0].body.idempotencyKey);
    expect(archives[1].body.expectedVersion).toBe(3);
    expect(api.projects[0]).toMatchObject({ version: 4 });
    expect(api.projects[0].archivedAt).not.toBeNull();
  },
);

test(
  'an unconfirmed project edit retries its original command; once observed, a later same edit is new',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    await page.goto('http://localhost:5173/#Project/OPS/Settings');
    const updates = () => api.writes.filter((w) => w.path === '/api/projects/OPS/update');

    // Unconfirmed: the retry resends the original key and version and replays.
    api.lose.add('/api/projects/OPS/update');
    await page.getByLabel('Project name').fill('Ops desk');
    await btn(page, 'Save project').click();
    await expect(page.getByRole('alert')).toBeVisible();
    await btn(page, 'Save project').click();
    await expect(page.getByRole('heading', { name: 'Ops desk', exact: true })).toBeVisible();
    expect(updates()[1].body).toEqual(updates()[0].body);
    expect(api.projects[0].version).toBe(2);

    // Lost again, then observed by refresh, then reversed by another tab.
    api.lose.add('/api/projects/OPS/update');
    await page.getByLabel('Project name').fill('Ops room');
    await btn(page, 'Save project').click();
    await expect(page.getByRole('alert')).toBeVisible();
    await reconcileVia(page, 'RB');
    await page.evaluate(() => (location.hash = '#Project/OPS/Settings'));
    await expect(page.getByRole('heading', { name: 'Ops room', exact: true })).toBeVisible();
    Object.assign(api.projects[0], { name: 'Ops desk', version: api.projects[0].version + 1 });
    await reconcileVia(page, 'RC');
    await page.evaluate(() => (location.hash = '#Project/OPS/Settings'));
    await expect(page.getByRole('heading', { name: 'Ops desk', exact: true })).toBeVisible();

    await page.getByLabel('Project name').fill('Ops room');
    await btn(page, 'Save project').click();
    await expect(page.getByRole('heading', { name: 'Ops room', exact: true })).toBeVisible();
    const last = updates().at(-1)!.body;
    expect(updates()).toHaveLength(4);
    expect(last.idempotencyKey).not.toBe(updates()[2].body.idempotencyKey);
    expect(last.expectedVersion).toBe(4);
    expect(api.projects[0]).toMatchObject({ name: 'Ops room', version: 5 });
  },
);

test(
  'an observed epic membership change does not swallow setting it again after reversal',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    const path = '/api/issues/iss-ops-1/epic';
    const dialog = page.getByRole('dialog');
    const openIssue = async () => {
      await page.evaluate(() => (location.hash = '#Project/OPS'));
      await btn(page, /Plan launch/).click();
    };
    await page.goto('http://localhost:5173/#Project/OPS');
    await openIssue();
    api.lose.add(path);
    await dialog.getByLabel('Epic').selectOption({ label: 'Launch' });
    await expect(dialog.getByRole('alert')).toBeVisible();
    await btn(page, 'Close panel').click();

    await reconcileVia(page, 'RD');
    await openIssue();
    await expect(dialog.getByLabel('Epic')).toHaveValue('epic-ops-1');
    await btn(page, 'Close panel').click();
    // Another tab removes the issue from the epic.
    Object.assign(api.issues[0], { storedEpicId: null, version: api.issues[0].version + 1 });
    await reconcileVia(page, 'RE');
    await openIssue();
    await expect(dialog.getByLabel('Epic')).toHaveValue('');

    await dialog.getByLabel('Epic').selectOption({ label: 'Launch' });
    await expect(dialog.getByLabel('Epic')).toHaveValue('epic-ops-1');
    const sets = api.writes.filter((w) => w.path === path);
    expect(sets).toHaveLength(2);
    expect(sets[1].body.idempotencyKey).not.toBe(sets[0].body.idempotencyKey);
    expect(sets[1].body.expectedVersion).toBe(3);
    expect(api.issues[0]).toMatchObject({ storedEpicId: 'epic-ops-1', version: 4 });
  },
);

test(
  'PC02-F1 an epic rename conflict shows the current epic and only a deliberate save replaces it',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    const path = '/api/epics/epic-ops-1/update';
    await page.goto('http://localhost:5173/#Project/OPS/Epics');
    await btn(page, 'Rename Launch').click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Title').fill('Launch week');
    // Another tab renames the epic first.
    Object.assign(api.epics[0], { title: 'Kickoff', version: 2 });
    await btn(page, 'Save epic').click();
    await expect(dialog.getByRole('alert')).toContainText('Kickoff');
    await expect(dialog.getByLabel('Title')).toHaveValue('Launch week');
    expect(api.epics[0].title).toBe('Kickoff');

    // Having seen the current epic, the owner saves again against its current version.
    await btn(page, 'Save epic').click();
    await expect(dialog).toHaveCount(0);
    const saves = api.writes.filter((w) => w.path === path);
    expect(saves.map((w) => w.body.expectedVersion)).toEqual([1, 2]);
    expect(saves[1].body.idempotencyKey).not.toBe(saves[0].body.idempotencyKey);
    expect(api.epics[0]).toMatchObject({ title: 'Launch week', version: 3 });
  },
);

test(
  'PC02-F1 a lost epic rename seen by a background refresh replays its original command',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    api.issues[0].activeRun = true;
    const path = '/api/epics/epic-ops-1/update';
    await page.goto('http://localhost:5173/#Project/OPS/Epics');
    await btn(page, 'Rename Launch').click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Title').fill('Launch week');
    api.lose.add(path);
    await btn(page, 'Save epic').click();
    await expect(dialog.getByRole('alert')).toBeVisible();

    // The run finishes and the refresh shows the committed rename while the form is open.
    api.issues[0].activeRun = false;
    await expect(page.getByRole('main').getByRole('button', { name: /^Launch week/ })).toBeVisible({
      timeout: 5000,
    });
    await btn(page, 'Save epic').click();
    await expect(dialog).toHaveCount(0);
    const saves = api.writes.filter((w) => w.path === path);
    expect(saves).toHaveLength(2);
    expect(saves[1].body).toEqual(saves[0].body);
    expect(api.epics[0]).toMatchObject({ title: 'Launch week', version: 2 });
  },
);

test(
  'PC02-F2 a lost project create seen by a background refresh replays instead of reporting a duplicate',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    api.issues[0].activeRun = true;
    await page.goto('http://localhost:5173/#Projects');
    await btn(page, 'New project').click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Name').fill('Garden');
    await dialog.getByLabel('Project key').fill('GRD');
    api.lose.add('/api/projects');
    await btn(page, 'Create project').click();
    await expect(dialog.getByRole('alert')).toBeVisible();

    api.issues[0].activeRun = false;
    await expect(page.getByRole('main')).toContainText('Garden', { timeout: 5000 });
    await btn(page, 'Create project').click();
    await expect(page.getByRole('heading', { name: 'Garden', exact: true })).toBeVisible();
    const creates = api.writes.filter((w) => w.path === '/api/projects');
    expect(creates).toHaveLength(2);
    expect(creates[1].body).toEqual(creates[0].body);
    expect(api.projects).toHaveLength(2);
  },
);

test(
  'PC02-F3 an archived API project disables planning and dispatch controls',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    Object.assign(api.projects[0], { archivedAt: '2026-12-16T00:00:00Z', version: 2 });
    await page.goto('http://localhost:5173/#Project/OPS');
    await expect(page.getByText('This project is archived')).toBeVisible();
    await expect(page.getByLabel('Move OPS-1')).toBeDisabled();
    await expect(btn(page, /Plan launch/)).toHaveAttribute('draggable', 'false');
    await btn(page, /Plan launch/).click();
    const dialog = page.getByRole('dialog');
    for (const control of [dialog.getByLabel('Priority'), dialog.getByLabel('Assignee')]) {
      await expect(control).toBeDisabled();
    }
    for (const name of [/Add subissue/, /Authorize and queue/, /and start/]) {
      await expect(dialog.getByRole('button', { name })).toBeDisabled();
    }
    await btn(page, 'Close panel').click();

    // With no active project, My issues offers no New issue.
    await page.evaluate(() => (location.hash = '#My-issues'));
    await expect(page.getByRole('heading', { name: 'My issues' })).toBeVisible();
    await expect(btn(page, 'New issue')).toBeDisabled();
    expect(api.writes).toEqual([]);
  },
);

test('PC02-F3 an archived demo project blocks planning and dispatch but keeps review', async ({
  page,
}) => {
  await open(page, 'Atlas');
  await tab(page, 'Settings').click();
  await btn(page, 'Archive project').click();
  await expect(page.getByText('This project is archived')).toBeVisible();
  await tab(page, 'Board').click();
  await expect(page.getByLabel('Move WEB-17')).toBeDisabled();
  await btn(page, /Add saved views/).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByLabel('Priority')).toBeDisabled();
  await expect(dialog.getByRole('button', { name: /Add subissue/ })).toBeDisabled();
  await expect(dialog.getByRole('button', { name: 'Authorize and queue' })).toBeDisabled();
  await btn(page, 'Close panel').click();

  // Non-dispatching review stays available; requesting changes would start work.
  await btn(page, /Redesign the dashboard/).click();
  await expect(dialog.getByRole('button', { name: 'Request changes' })).toBeDisabled();
  await expect(dialog.getByRole('button', { name: /Accept revision/ })).toBeEnabled();
  await btn(page, 'Close panel').click();

  // New issue from My issues defaults to an active project.
  await page.locator('nav').getByRole('button', { name: 'My issues', exact: true }).click();
  await btn(page, 'New issue').click();
  await expect(dialog.getByLabel('Project')).not.toHaveValue('WEB');
  await expect(dialog.getByLabel('Project').locator('option', { hasText: 'Atlas' })).toHaveCount(0);
});

test(
  'PC02-F4 an empty workspace redirects a project link and offers no phantom board',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    await page.goto('http://localhost:5173/#Project/OPS');
    await expect(page.getByText('No projects yet.')).toBeVisible();
    await expect(page.getByRole('heading', { name: 'Project', exact: true })).toHaveCount(0);
    await page.evaluate(() => (location.hash = '#My-issues'));
    await expect(page.getByRole('heading', { name: 'My issues' })).toBeVisible();
    await expect(btn(page, 'New issue')).toBeDisabled();
    expect(api.writes).toEqual([]);
  },
);

test(
  'PC02-F5 a lost create with an epic does not leak a pending intent into a later create',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    const path = '/api/projects/OPS/issues';
    await page.goto('http://localhost:5173/#Project/OPS');
    const dialog = page.getByRole('dialog');
    await btn(page, 'New issue').click();
    await dialog.getByLabel('Title').fill('Plan');
    await dialog.getByLabel('Epic').selectOption({ label: 'Launch' });
    api.lose.add(path);
    await btn(page, 'Create issue').click();
    await expect(dialog.getByRole('alert')).toBeVisible();

    // A changed input is a new intent; its stale version conflicts, then a fresh submit succeeds.
    await dialog.getByLabel('Epic').selectOption('');
    await btn(page, 'Create issue').click();
    await expect(dialog.getByRole('alert')).toContainText('changed elsewhere');
    await btn(page, 'Create issue').click();
    await expect(dialog.getByRole('heading', { name: 'Plan' })).toBeVisible();
    await btn(page, 'Close panel').click();
    expect(api.issues).toHaveLength(3);

    // A later, deliberate create with the first input is new, not a replay of the lost one.
    await btn(page, 'New issue').click();
    await dialog.getByLabel('Title').fill('Plan');
    await dialog.getByLabel('Epic').selectOption({ label: 'Launch' });
    await btn(page, 'Create issue').click();
    await expect(dialog.getByRole('heading', { name: 'Plan' })).toBeVisible();
    const creates = api.writes.filter((w) => w.path === path);
    expect(new Set(creates.map((w) => w.body.idempotencyKey)).size).toBe(4);
    expect(api.issues).toHaveLength(4);
  },
);

test(
  'PC02-Q1 a project settings conflict keeps the draft and only a deliberate save applies it',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    const path = '/api/projects/OPS/update';
    await page.goto('http://localhost:5173/#Project/OPS/Settings');
    await page.getByLabel('Project name').fill('Operations Hub');
    await page.getByLabel('Project description').fill('Updated charter');
    // Another tab creates an issue, advancing the project version.
    api.projects[0].version = 2;
    await btn(page, 'Save project').click();
    await expect(page.getByRole('alert')).toContainText('changed elsewhere');
    await expect(page.getByLabel('Project name')).toHaveValue('Operations Hub');
    await expect(page.getByLabel('Project description')).toHaveValue('Updated charter');
    expect(api.projects[0].name).toBe('Operations');

    await btn(page, 'Save project').click();
    await expect(page.getByRole('heading', { name: 'Operations Hub', exact: true })).toBeVisible();
    const saves = api.writes.filter((w) => w.path === path);
    expect(saves.map((w) => w.body.expectedVersion)).toEqual([1, 2]);
    expect(api.projects[0]).toMatchObject({ description: 'Updated charter', version: 3 });
  },
);

test(
  'PC02-Q1 a background refresh keeps an unsaved settings draft and its original version',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    api.issues[0].activeRun = true;
    await page.goto('http://localhost:5173/#Project/OPS/Settings');
    await page.getByLabel('Project name').fill('Ops desk');
    // Elsewhere the project advances; then a background refresh lands.
    api.projects[0].version = 2;
    const loads = api.projectLoads;
    api.issues[0].activeRun = false;
    await expect.poll(() => api.projectLoads, { timeout: 5000 }).toBeGreaterThan(loads);
    await expect(page.getByLabel('Project name')).toHaveValue('Ops desk');

    // The draft was made against v1, so saving it is a conflict, never a silent rebase.
    await btn(page, 'Save project').click();
    await expect(page.getByRole('alert')).toContainText('changed elsewhere');
    expect(api.writes.at(-1)?.body.expectedVersion).toBe(1);
    expect(api.projects[0].name).toBe('Operations');
    await expect(page.getByLabel('Project name')).toHaveValue('Ops desk');
  },
);

test(
  'PC02-Q2 a new project form after an abandoned lost create is a new request',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    await page.goto('http://localhost:5173/#Projects');
    const dialog = page.getByRole('dialog');
    const fill = async () => {
      await btn(page, 'New project').click();
      await dialog.getByLabel('Name').fill('Garden');
      await dialog.getByLabel('Project key').fill('GRD');
    };
    await fill();
    api.lose.add('/api/projects');
    await btn(page, 'Create project').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    await btn(page, 'Close panel').click();

    // A brand-new form is not a retry: the server reports the existing key.
    await fill();
    await btn(page, 'Create project').click();
    await expect(dialog.getByRole('alert')).toContainText('already uses');
    const creates = api.writes.filter((w) => w.path === '/api/projects');
    expect(creates).toHaveLength(2);
    expect(creates[1].body.idempotencyKey).not.toBe(creates[0].body.idempotencyKey);
  },
);

test(
  'PC02-Q2 a new issue form after an abandoned lost create creates a new issue',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    const path = '/api/projects/OPS/issues';
    await page.goto('http://localhost:5173/#Project/OPS');
    const dialog = page.getByRole('dialog');
    await btn(page, 'New issue').click();
    await dialog.getByLabel('Title').fill('Weekly check');
    api.lose.add(path);
    await btn(page, 'Create issue').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    await btn(page, 'Close panel').click();

    await btn(page, 'New issue').click();
    await dialog.getByLabel('Title').fill('Weekly check');
    await btn(page, 'Create issue').click();
    // The new form's version predates the lost create, so it conflicts rather than replaying it.
    await expect(dialog.getByRole('alert')).toContainText('changed elsewhere');
    await btn(page, 'Create issue').click();
    await expect(dialog.getByRole('heading', { name: 'Weekly check' })).toBeVisible();
    const creates = api.writes.filter((w) => w.path === path);
    expect(new Set(creates.map((w) => w.body.idempotencyKey)).size).toBe(3);
    expect(api.issues.filter((i) => i.title === 'Weekly check')).toHaveLength(2);
  },
);

test(
  'PC02-Q3 a replayed archive whose effect was reversed is reported, not shown as success',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    const path = '/api/projects/OPS/archive';
    await page.goto('http://localhost:5173/#Project/OPS/Settings');
    api.lose.add(path);
    await btn(page, 'Archive project').click();
    await expect(page.getByRole('alert')).toBeVisible();
    // Another tab restores the project before this tab refreshes.
    Object.assign(api.projects[0], { archivedAt: null, version: 3 });
    await reconcileVia(page, 'RQ');
    await page.evaluate(() => (location.hash = '#Project/OPS/Settings'));
    await expect(btn(page, 'Archive project')).toBeVisible();

    await btn(page, 'Archive project').click();
    await expect(page.getByRole('alert')).toContainText('already applied');
    await expect(page.getByText('This project is archived')).toHaveCount(0);
    expect(api.projects[0]).toMatchObject({ archivedAt: null, version: 3 });

    // Only a separate, deliberate action archives it now.
    await btn(page, 'Archive project').click();
    await expect(page.getByText('This project is archived')).toBeVisible();
    const archives = api.writes.filter((w) => w.path === path);
    expect(archives).toHaveLength(3);
    expect(archives[1].body).toEqual(archives[0].body);
    expect(archives[2].body.idempotencyKey).not.toBe(archives[0].body.idempotencyKey);
    expect(archives[2].body.expectedVersion).toBe(3);
  },
);

test(
  'PC02-Q3 a replayed epic membership whose effect was reversed is reported, not shown as success',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    const path = '/api/issues/iss-ops-1/epic';
    const dialog = page.getByRole('dialog');
    await page.goto('http://localhost:5173/#Project/OPS');
    await btn(page, /Plan launch/).click();
    api.lose.add(path);
    await dialog.getByLabel('Epic').selectOption({ label: 'Launch' });
    await expect(dialog.getByRole('alert')).toBeVisible();
    await btn(page, 'Close panel').click();
    Object.assign(api.issues[0], { storedEpicId: null, version: 3 });
    await reconcileVia(page, 'RS');
    await page.evaluate(() => (location.hash = '#Project/OPS'));
    await btn(page, /Plan launch/).click();
    await expect(dialog.getByLabel('Epic')).toHaveValue('');

    await dialog.getByLabel('Epic').selectOption({ label: 'Launch' });
    await expect(dialog.getByRole('alert')).toContainText('already applied');
    await expect(dialog.getByLabel('Epic')).toHaveValue('');
    expect(api.issues[0]).toMatchObject({ storedEpicId: null, version: 3 });

    await dialog.getByLabel('Epic').selectOption({ label: 'Launch' });
    await expect(dialog.getByLabel('Epic')).toHaveValue('epic-ops-1');
    const sets = api.writes.filter((w) => w.path === path);
    expect(sets).toHaveLength(3);
    expect(sets[2].body).toMatchObject({ expectedVersion: 3 });
    expect(api.issues[0]).toMatchObject({ storedEpicId: 'epic-ops-1', version: 4 });
  },
);

test(
  'PC02-Q4 an older background refresh cannot overwrite state from a newer one',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    api.issues[0].activeRun = true;
    // Hold the board read of the next background refresh until the owner's write has landed.
    let hold = false;
    let release = () => {};
    const released = new Promise<void>((r) => (release = r));
    let held = () => {};
    const isHeld = new Promise<void>((r) => (held = r));
    await page.route('**/api/projects/OPS/board', async (route) => {
      if (hold) {
        hold = false;
        held();
        await released;
      }
      await route.fallback();
    });
    await page.goto('http://localhost:5173/#Projects');
    await btn(page, 'New project').click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Name').fill('Planning');
    await dialog.getByLabel('Project key').fill('PLAN');

    hold = true;
    api.issues[0].activeRun = false;
    await isHeld;
    await btn(page, 'Create project').click();
    await expect(page.getByRole('heading', { name: 'Planning', exact: true })).toBeVisible();
    release();
    // Let the stale read finish; it must not roll back the newer state or leave the project.
    await page.waitForTimeout(500);
    await expect(page.getByRole('heading', { name: 'Planning', exact: true })).toBeVisible();
  },
);

test(
  'PC02-Q4 a superseded read that fails does not turn a committed write into an error',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    api.issues[0].activeRun = true;
    // The create's own refresh stalls on the new board and finally fails.
    let hold = true;
    let release = () => {};
    const released = new Promise<void>((r) => (release = r));
    let held = () => {};
    const isHeld = new Promise<void>((r) => (held = r));
    await page.route('**/api/projects/PLAN/board', async (route) => {
      if (!hold) return route.fallback();
      hold = false;
      held();
      await released;
      return route.fulfill({ status: 500, json: { error: 'server_error' } });
    });
    await page.goto('http://localhost:5173/#Projects');
    await btn(page, 'New project').click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Name').fill('Planning');
    await dialog.getByLabel('Project key').fill('PLAN');
    await btn(page, 'Create project').click();
    await isHeld;

    // Meanwhile a newer background refresh loads the created project successfully.
    api.issues[0].activeRun = false;
    await expect(page.getByRole('main')).toContainText('Planning', { timeout: 5000 });
    release();
    await expect(page.getByRole('heading', { name: 'Planning', exact: true })).toBeVisible();
    await expect(dialog).toHaveCount(0);
    expect(api.writes.filter((w) => w.path === '/api/projects')).toHaveLength(1);
  },
);

test(
  'PC02-Q5 editing or deleting an epic deleted elsewhere refreshes and says it no longer exists',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    api.epics.push({
      id: 'epic-ops-2',
      projectKey: 'OPS',
      title: 'Wrap-up',
      description: '',
      position: 2,
      version: 1,
    });
    await page.goto('http://localhost:5173/#Project/OPS/Epics');
    await expect(btn(page, 'Delete Wrap-up')).toBeVisible();

    // Another tab deletes Wrap-up; a stale delete refreshes it away with a readable message.
    api.epics.splice(1, 1);
    await btn(page, 'Delete Wrap-up').click();
    await expect(page.getByRole('alert')).toContainText('no longer exists');
    await expect(btn(page, /^Wrap-up/)).toHaveCount(0);
    await expect(btn(page, /^Launch/)).toBeVisible();

    // Another tab deletes Launch while its rename form is open.
    await btn(page, 'Rename Launch').click();
    const dialog = page.getByRole('dialog');
    api.epics.splice(0, 1);
    await dialog.getByLabel('Title').fill('Launch v2');
    await btn(page, 'Save epic').click();
    await expect(dialog.getByRole('alert')).toHaveText('This epic no longer exists.');
    await btn(page, 'Close panel').click();
    await expect(btn(page, /^Launch/)).toHaveCount(0);
    await expect(page.getByText('No epics yet.')).toBeVisible();
  },
);

for (const [change, apply] of [
  ['overwritten', { title: 'Kickoff', version: 3 }],
  ['reverted', { title: 'Launch', version: 3 }],
] as const) {
  test(
    `PC02-R1 a lost epic rename ${change} elsewhere is reported on retry, keeping the draft`,
    { tag: '@mock-api' },
    async ({ page }, info) => {
      test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
      const api = await planningApi(page);
      seedPlanning(api);
      const path = '/api/epics/epic-ops-1/update';
      await page.goto('http://localhost:5173/#Project/OPS/Epics');
      await btn(page, 'Rename Launch').click();
      const dialog = page.getByRole('dialog');
      await dialog.getByLabel('Title').fill('Launch week');
      api.lose.add(path);
      await btn(page, 'Save epic').click();
      await expect(dialog.getByRole('alert')).toBeVisible();
      // The rename committed (v2); another tab then changes the epic again (v3).
      expect(api.epics[0]).toMatchObject({ title: 'Launch week', version: 2 });
      Object.assign(api.epics[0], apply);

      // Retrying replays the stale receipt: nothing new is written and the owner is told.
      await btn(page, 'Save epic').click();
      await expect(dialog.getByRole('alert')).toContainText('already applied');
      await expect(dialog.getByRole('alert')).toContainText(`now titled “${apply.title}”`);
      await expect(dialog.getByLabel('Title')).toHaveValue('Launch week');
      expect(api.epics[0]).toMatchObject(apply);
      const saves = () => api.writes.filter((w) => w.path === path);
      expect(saves()).toHaveLength(2);
      expect(saves()[1].body).toEqual(saves()[0].body);

      // Only a separate, deliberate save applies the draft, as a new request at v3.
      await btn(page, 'Save epic').click();
      await expect(dialog).toHaveCount(0);
      expect(saves()).toHaveLength(3);
      expect(saves()[2].body.idempotencyKey).not.toBe(saves()[0].body.idempotencyKey);
      expect(saves()[2].body.expectedVersion).toBe(3);
      expect(api.epics[0]).toMatchObject({ title: 'Launch week', version: 4 });
    },
  );
}

test(
  'PC02-R1 a lost epic rename deleted elsewhere is reported on retry, keeping the draft',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    const path = '/api/epics/epic-ops-1/update';
    await page.goto('http://localhost:5173/#Project/OPS/Epics');
    await btn(page, 'Rename Launch').click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Title').fill('Launch week');
    api.lose.add(path);
    await btn(page, 'Save epic').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    api.epics.splice(0, 1);

    await btn(page, 'Save epic').click();
    await expect(dialog.getByRole('alert')).toHaveText('This epic no longer exists.');
    await expect(dialog.getByLabel('Title')).toHaveValue('Launch week');
    const saves = () => api.writes.filter((w) => w.path === path);
    expect(saves()).toHaveLength(2);
    expect(saves()[1].body).toEqual(saves()[0].body);
    await btn(page, 'Save epic').click();
    await expect(dialog.getByRole('alert')).toHaveText('This epic no longer exists.');
    expect(saves()).toHaveLength(2);
    await btn(page, 'Close panel').click();
    await expect(page.getByText('No epics yet.')).toBeVisible();
  },
);

test(
  'PC02-R1 a lost epic rename observed by refresh then overwritten still replays and detects divergence',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    api.issues[0].activeRun = true;
    const path = '/api/epics/epic-ops-1/update';
    await page.goto('http://localhost:5173/#Project/OPS/Epics');
    await btn(page, 'Rename Launch').click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Title').fill('Launch week');
    api.lose.add(path);
    await btn(page, 'Save epic').click();
    await expect(dialog.getByRole('alert')).toBeVisible();

    // Background refresh sees v2 without retiring the open form's pending intent.
    api.issues[0].activeRun = false;
    await expect(page.getByRole('main').getByRole('button', { name: /^Launch week/ })).toBeVisible({
      timeout: 5000,
    });
    Object.assign(api.epics[0], { title: 'Kickoff', version: 3 });

    // Retrying still replays the original command and reports the divergence.
    await btn(page, 'Save epic').click();
    await expect(dialog.getByRole('alert')).toContainText('already applied');
    await expect(dialog.getByRole('alert')).toContainText('now titled “Kickoff”');
    await expect(dialog.getByLabel('Title')).toHaveValue('Launch week');
    const saves = () => api.writes.filter((w) => w.path === path);
    expect(saves()).toHaveLength(2);
    expect(saves()[1].body).toEqual(saves()[0].body);

    // Only a deliberate fresh save applies the draft at v3.
    await btn(page, 'Save epic').click();
    await expect(dialog).toHaveCount(0);
    expect(saves()).toHaveLength(3);
    expect(saves()[2].body.idempotencyKey).not.toBe(saves()[0].body.idempotencyKey);
    expect(saves()[2].body.expectedVersion).toBe(3);
    expect(api.epics[0]).toMatchObject({ title: 'Launch week', version: 4 });
  },
);

test(
  'PC02-R1 a lost epic create deleted and replaced by a same-titled epic is reported on retry',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    const path = '/api/projects/OPS/epics';
    await page.goto('http://localhost:5173/#Project/OPS/Epics');
    await btn(page, 'New epic').click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Title').fill('Beds');
    api.lose.add(path);
    await btn(page, 'Create epic').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    // Another tab deletes the created epic and adds a different one with the same title.
    const created = api.epics.find((e) => e.title === 'Beds')!;
    api.epics.splice(api.epics.indexOf(created), 1, {
      ...created,
      id: 'epic-replacement',
      version: 1,
    });

    // The replay names the deleted epic's ID; the same-titled replacement is not mistaken for it.
    await btn(page, 'Create epic').click();
    await expect(dialog.getByRole('alert')).toContainText('deleted elsewhere');
    await expect(dialog.getByLabel('Title')).toHaveValue('Beds');
    expect(api.epics.filter((e) => e.title === 'Beds').map((e) => e.id)).toEqual(['epic-replacement']);
    const creates = () => api.writes.filter((w) => w.path === path);
    expect(creates()).toHaveLength(2);
    expect(creates()[1].body).toEqual(creates()[0].body);

    // Creating again is a deliberate, fresh request.
    await btn(page, 'Create epic').click();
    await expect(dialog).toHaveCount(0);
    expect(creates()).toHaveLength(3);
    expect(creates()[2].body.idempotencyKey).not.toBe(creates()[0].body.idempotencyKey);
    expect(api.epics.filter((e) => e.title === 'Beds')).toHaveLength(2);
  },
);

test(
  'PC02-R1 a lost epic create renamed elsewhere is reported on retry without duplicating',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    const path = '/api/projects/OPS/epics';
    await page.goto('http://localhost:5173/#Project/OPS/Epics');
    await btn(page, 'New epic').click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Title').fill('Beds');
    api.lose.add(path);
    await btn(page, 'Create epic').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    const created = api.epics.find((e) => e.title === 'Beds')!;
    Object.assign(created, { title: 'Planters', version: 2 });

    // Replaying the receipt detects that the created epic's state diverged elsewhere.
    await btn(page, 'Create epic').click();
    await expect(dialog.getByRole('alert')).toContainText('changed elsewhere');
    await expect(dialog.getByRole('alert')).toContainText('now titled “Planters”');
    await expect(dialog.getByLabel('Title')).toHaveValue('Beds');
    const creates = () => api.writes.filter((w) => w.path === path);
    expect(creates()).toHaveLength(2);
    expect(creates()[1].body).toEqual(creates()[0].body);
    expect(api.epics.map((e) => e.title)).toEqual(['Launch', 'Planters']);

    // Only a separate, deliberate click adds a new epic.
    await btn(page, 'Create epic').click();
    await expect(dialog).toHaveCount(0);
    expect(creates()).toHaveLength(3);
    expect(creates()[2].body.idempotencyKey).not.toBe(creates()[0].body.idempotencyKey);
    expect(api.epics.map((e) => e.title)).toEqual(['Launch', 'Planters', 'Beds']);
  },
);

test('local demo epics keep stable identities across rename and filtering', async ({ page }) => {
  await open(page, 'Atlas');
  await tab(page, 'Epics').click();
  await btn(page, 'New epic').click();
  await page.getByLabel('Title').fill('Onboarding');
  await btn(page, 'Create epic').click();
  await expect(btn(page, /^Onboarding/)).toContainText('0/0 complete');
  await btn(page, 'Rename Data pipeline').click();
  await page.getByLabel('Title').fill('Ingestion');
  await btn(page, 'Save epic').click();
  await expect(btn(page, /^Ingestion/)).toBeVisible();
  await btn(page, /^Ingestion/).click();
  await expect(btn(page, /Cache daily totals/)).toBeVisible();
  await page.reload();
  await open(page, 'Atlas');
  await tab(page, 'Epics').click();
  await expect(btn(page, /^Ingestion/)).toBeVisible();
});

/** A second OPS issue, optionally running so the workspace polls and refreshes in the background. */
function seedSecondIssue(api: Awaited<ReturnType<typeof planningApi>>, activeRun = false) {
  api.issues.push({
    ...api.issues[0],
    id: 'iss-ops-2',
    key: 'OPS-2',
    number: 2,
    title: 'Book venue',
    scopeId: 'scope-ops-2',
    position: 2,
    activeRun,
  });
}

test(
  'PC02-U1 a lost scope save seen by a background refresh keeps the draft and resends its original command',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    seedSecondIssue(api, true);
    const path = '/api/issues/iss-ops-1/update';
    await page.goto('http://localhost:5173/#Project/OPS');
    await btn(page, /Plan launch/).click();
    const dialog = page.getByRole('dialog');
    await btn(page, 'Edit scope').click();
    await dialog.getByLabel('Scope description').fill('Venue and date');
    api.lose.add(path);
    await btn(page, 'Save new scope').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    expect(api.issues[0]).toMatchObject({ description: 'Venue and date', version: 2 });

    // The unrelated run ends; a background refresh shows the committed scope. The open draft
    // and its unresolved command are untouched.
    const loads = api.projectLoads;
    api.issues[1].activeRun = false;
    await expect.poll(() => api.projectLoads, { timeout: 5000 }).toBeGreaterThan(loads);
    await expect(dialog.getByRole('region', { name: 'Current scope' })).toContainText('Venue and date');
    await expect(dialog.getByLabel('Scope description')).toHaveValue('Venue and date');

    await btn(page, 'Save new scope').click();
    await expect(dialog.getByLabel('Scope description')).toHaveCount(0);
    const saves = api.writes.filter((w) => w.path === path);
    expect(saves).toHaveLength(2);
    expect(saves[1].body).toEqual(saves[0].body);
    expect(saves[0].body).toMatchObject({ expectedVersion: 1, scopeId: 'scope-ops-1' });
    expect(api.issues[0].version).toBe(2);
  },
);

test(
  'PC02-U2 a background refresh keeps a prerequisite selection; a stale save needs a deliberate retry',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    seedSecondIssue(api);
    api.issues[0].activeRun = true;
    const path = '/api/issues/iss-ops-2/dependencies';
    await page.goto('http://localhost:5173/#Project/OPS');
    await btn(page, /Book venue/).click();
    const dialog = page.getByRole('dialog');
    await btn(page, 'Edit prerequisites').click();
    await dialog.getByLabel('OPS-1 · Plan launch').check();

    // Elsewhere OPS-2 advances, then a background refresh lands; the selection is kept.
    api.issues[1].version = 2;
    const loads = api.projectLoads;
    api.issues[0].activeRun = false;
    await expect.poll(() => api.projectLoads, { timeout: 5000 }).toBeGreaterThan(loads);
    await expect(dialog.getByLabel('OPS-1 · Plan launch')).toBeChecked();

    // The selection was made against v1, so the save conflicts rather than silently rebasing.
    await btn(page, 'Save prerequisites').click();
    await expect(dialog.getByRole('alert')).toContainText('changed elsewhere');
    await expect(dialog.getByLabel('OPS-1 · Plan launch')).toBeChecked();
    expect(api.issues[1].dependencyIds ?? []).toEqual([]);

    await btn(page, 'Save prerequisites').click();
    await expect(
      dialog.getByRole('region', { name: 'Prerequisites' }).getByRole('button', { name: /OPS-1/ }),
    ).toBeVisible();
    const saves = api.writes.filter((w) => w.path === path);
    expect(saves.map((w) => w.body.expectedVersion)).toEqual([1, 2]);
    expect(saves[1].body.idempotencyKey).not.toBe(saves[0].body.idempotencyKey);
    expect(saves[1].body).toMatchObject({ scopeId: 'scope-ops-2', requiresIssueIds: ['iss-ops-1'] });
    expect(api.issues[1]).toMatchObject({ dependencyIds: ['iss-ops-1'], version: 3 });
  },
);

test('PC02-U3 the browser-storage demo simulates scope and prerequisite edits visibly', async ({
  page,
}) => {
  await open(page, 'Atlas');
  await btn(page, /Add saved views/).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('Simulated in this browser');
  await btn(page, 'Edit scope').click();
  await dialog.getByLabel('Scope acceptance criteria').fill('Saved views survive reload');
  await btn(page, 'Save new scope').click();
  await expect(dialog.getByRole('region', { name: 'Current scope' })).toContainText(
    'Saved views survive reload',
  );
  await btn(page, 'Edit prerequisites').click();
  await dialog.getByLabel('WEB-15 · Add CSV export').check();
  await btn(page, 'Save prerequisites').click();
  const prereqs = dialog.getByRole('region', { name: 'Prerequisites' });
  await expect(prereqs).toContainText('Waiting on 1 of 1');

  // The simulation applies the same rules: dispatch waits, and cycles are refused.
  await btn(page, 'Authorize and queue').click();
  await expect(dialog.getByRole('alert')).toContainText('Prerequisites are not done');
  await prereqs.getByRole('button', { name: /WEB-15/ }).click();
  await expect(dialog.getByRole('heading', { name: 'WEB-15', exact: true })).toBeVisible();
  await btn(page, 'Edit prerequisites').click();
  await dialog.getByLabel('WEB-17 · Add saved views').check();
  await btn(page, 'Save prerequisites').click();
  await expect(dialog.getByRole('alert')).toContainText('cycle');

  await page.reload();
  await btn(page, /Add saved views/).click();
  await expect(dialog.getByRole('region', { name: 'Prerequisites' })).toContainText('Add CSV export');
  await expect(dialog.getByRole('region', { name: 'Current scope' })).toContainText(
    'Saved views survive reload',
  );
});

// Switches the open issue panel away from Overview and back, as an owner checking evidence would.
async function tabAwayAndBack(page: Page) {
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'Discussion', exact: true }).click();
  await expect(dialog.getByRole('region', { name: 'Current scope' })).toHaveCount(0);
  await dialog.getByRole('button', { name: 'Execution', exact: true }).click();
  await dialog.getByRole('button', { name: 'Overview', exact: true }).click();
}

test(
  'PC02-V1 a replayed scope save whose issue moved on elsewhere reports divergence and keeps the draft',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    const path = '/api/issues/iss-ops-1/update';
    await page.goto('http://localhost:5173/#Project/OPS');
    await btn(page, /Plan launch/).click();
    const dialog = page.getByRole('dialog');
    await btn(page, 'Edit scope').click();
    await dialog.getByLabel('Scope description').fill('Venue and date');
    api.lose.add(path);
    await btn(page, 'Save new scope').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    const committedScope = api.issues[0].scopeId;
    expect(api.issues[0]).toMatchObject({
      description: 'Venue and date',
      status: 'backlog',
      version: 2,
    });

    // Another tab authorizes it: same text and scope, later state and version.
    Object.assign(api.issues[0], { status: 'todo', version: 3 });
    await btn(page, 'Save new scope').click();
    await expect(dialog.getByRole('alert')).toContainText('changed elsewhere');
    await expect(dialog.getByLabel('Scope description')).toHaveValue('Venue and date');
    await expect(dialog.getByText('New scope saved')).toHaveCount(0);
    expect(api.issues[0]).toMatchObject({ status: 'todo', version: 3, scopeId: committedScope });
    let saves = api.writes.filter((w) => w.path === path);
    expect(saves).toHaveLength(2);
    expect(saves[1].body).toEqual(saves[0].body);
    // The current scope already reads as the draft: Save is disabled and no notice promises it.
    await expect(btn(page, 'Save new scope')).toBeDisabled();
    await expect(dialog).toContainText('already matches your draft');
    await expect(dialog).not.toContainText(/save again/i);
    await expect(dialog).not.toContainText('newer scope');

    // Only a deliberate, changed save writes again: new key, current version and scope.
    await dialog.getByLabel('Scope description').fill('Venue, date and budget');
    await btn(page, 'Save new scope').click();
    await expect(dialog.getByLabel('Scope description')).toHaveCount(0);
    saves = api.writes.filter((w) => w.path === path);
    expect(saves).toHaveLength(3);
    expect(saves[2].body.idempotencyKey).not.toBe(saves[0].body.idempotencyKey);
    expect(saves[2].body).toMatchObject({ expectedVersion: 3, scopeId: committedScope });
    expect(api.issues[0]).toMatchObject({ status: 'backlog', version: 4 });
  },
);

test(
  'PC02-V2 a replayed prerequisite save after a scope changed away and back reports divergence',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    seedSecondIssue(api);
    const path = '/api/issues/iss-ops-2/dependencies';
    await page.goto('http://localhost:5173/#Project/OPS');
    await btn(page, /Book venue/).click();
    const dialog = page.getByRole('dialog');
    await btn(page, 'Edit prerequisites').click();
    await dialog.getByLabel('OPS-1 · Plan launch').check();
    api.lose.add(path);
    await btn(page, 'Save prerequisites').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    expect(api.issues[1]).toMatchObject({ dependencyIds: ['iss-ops-1'], version: 2 });

    // Elsewhere the scope text changes away and back: identical text and prerequisites, new scope.
    Object.assign(api.issues[1], { scopeId: 'scope-ops-2-again', version: 4 });
    await btn(page, 'Save prerequisites').click();
    await expect(dialog.getByRole('alert')).toContainText('changed elsewhere');
    await expect(dialog.getByLabel('OPS-1 · Plan launch')).toBeChecked();
    await expect(dialog.getByText('Prerequisites saved')).toHaveCount(0);
    let saves = api.writes.filter((w) => w.path === path);
    expect(saves).toHaveLength(2);
    expect(saves[1].body).toEqual(saves[0].body);
    expect(api.issues[1].version).toBe(4);
    // The current prerequisites already equal the selection: no save is possible or promised.
    await expect(btn(page, 'Save prerequisites')).toBeDisabled();
    await expect(dialog).toContainText('already match your selection');
    await expect(dialog).not.toContainText(/save again/i);

    await dialog.getByLabel('OPS-1 · Plan launch').uncheck();
    await btn(page, 'Save prerequisites').click();
    await expect(dialog.getByText('Prerequisites saved')).toBeVisible();
    saves = api.writes.filter((w) => w.path === path);
    expect(saves).toHaveLength(3);
    expect(saves[2].body.idempotencyKey).not.toBe(saves[0].body.idempotencyKey);
    expect(saves[2].body).toMatchObject({
      expectedVersion: 4,
      scopeId: 'scope-ops-2-again',
      requiresIssueIds: [],
    });
  },
);

test(
  'PC02-V3 a scope draft keeps its retry identity, notes and base across tab switches in one panel',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    seedSecondIssue(api);
    const path = '/api/issues/iss-ops-1/update';
    const saves = () => api.writes.filter((w) => w.path === path);
    await page.goto('http://localhost:5173/#Project/OPS');
    await btn(page, /Plan launch/).click();
    const dialog = page.getByRole('dialog');

    // Lost response, then tab away and back: the draft, note and original command survive.
    await btn(page, 'Edit scope').click();
    await dialog.getByLabel('Scope description').fill('Venue and date');
    api.lose.add(path);
    await btn(page, 'Save new scope').click();
    await expect(dialog.getByText('outcome is unknown')).toBeVisible();
    await tabAwayAndBack(page);
    await expect(dialog.getByLabel('Scope description')).toHaveValue('Venue and date');
    await expect(dialog.getByText('outcome is unknown')).toBeVisible();
    expect(saves()).toHaveLength(1);
    await btn(page, 'Save new scope').click();
    await expect(dialog.getByLabel('Scope description')).toHaveCount(0);
    expect(saves()).toHaveLength(2);
    expect(saves()[1].body).toEqual(saves()[0].body);

    // Validation failure, then tab away and back: every field is kept and nothing is resent.
    await btn(page, 'Edit scope').click();
    const longTitle = 'x'.repeat(201);
    await dialog.getByLabel('Scope title').fill(longTitle);
    await dialog.getByLabel('Scope acceptance criteria').fill('Budget approved');
    await btn(page, 'Save new scope').click();
    await expect(dialog.getByRole('alert')).toContainText('rejected');
    await tabAwayAndBack(page);
    await expect(dialog.getByLabel('Scope title')).toHaveValue(longTitle);
    await expect(dialog.getByLabel('Scope acceptance criteria')).toHaveValue('Budget approved');
    expect(saves()).toHaveLength(3);

    // Stale: the note and the rebased pins survive the tab switch; one deliberate save applies.
    await dialog.getByLabel('Scope title').fill('Plan the launch');
    api.issues[0].version = 3;
    await btn(page, 'Save new scope').click();
    await expect(dialog.getByText('save again to replace it')).toBeVisible();
    await tabAwayAndBack(page);
    await expect(dialog.getByText('save again to replace it')).toBeVisible();
    await expect(dialog.getByLabel('Scope title')).toHaveValue('Plan the launch');
    expect(saves()).toHaveLength(4);
    expect(saves()[3].body.expectedVersion).toBe(2);
    await btn(page, 'Save new scope').click();
    await expect(dialog.getByLabel('Scope title')).toHaveCount(0);
    expect(saves()).toHaveLength(5);
    expect(saves()[4].body).toMatchObject({ expectedVersion: 3, title: 'Plan the launch' });
    expect(saves()[4].body.idempotencyKey).not.toBe(saves()[3].body.idempotencyKey);

    // Drafts belong to the open panel: another issue, or reopening, starts clean.
    await btn(page, 'Edit scope').click();
    await dialog.getByLabel('Scope description').fill('Unsaved elsewhere');
    await btn(page, 'Close panel').click();
    await btn(page, /Book venue/).click();
    await expect(dialog.getByLabel('Scope description')).toHaveCount(0);
    await btn(page, 'Close panel').click();
    await btn(page, /Plan the launch/).click();
    await expect(dialog.getByLabel('Scope description')).toHaveCount(0);
    expect(saves()).toHaveLength(5);
  },
);

test(
  'PC02-V4 a prerequisite selection keeps its retry identity and stale note across tab switches',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    seedSecondIssue(api);
    const path = '/api/issues/iss-ops-2/dependencies';
    const saves = () => api.writes.filter((w) => w.path === path);
    await page.goto('http://localhost:5173/#Project/OPS');
    await btn(page, /Book venue/).click();
    const dialog = page.getByRole('dialog');
    await btn(page, 'Edit prerequisites').click();
    await dialog.getByLabel('OPS-1 · Plan launch').check();
    api.lose.add(path);
    await btn(page, 'Save prerequisites').click();
    await expect(dialog.getByText('outcome is unknown')).toBeVisible();
    await tabAwayAndBack(page);
    await expect(dialog.getByLabel('OPS-1 · Plan launch')).toBeChecked();
    await expect(dialog.getByText('outcome is unknown')).toBeVisible();
    expect(saves()).toHaveLength(1);
    await btn(page, 'Save prerequisites').click();
    await expect(dialog.getByText('Prerequisites saved')).toBeVisible();
    expect(saves()).toHaveLength(2);
    expect(saves()[1].body).toEqual(saves()[0].body);

    // Stale selection: note and pins survive a tab switch; one deliberate save applies.
    await btn(page, 'Edit prerequisites').click();
    await dialog.getByLabel('OPS-1 · Plan launch').uncheck();
    api.issues[1].version = 3;
    await btn(page, 'Save prerequisites').click();
    await expect(dialog.getByText('save again to apply it')).toBeVisible();
    await tabAwayAndBack(page);
    await expect(dialog.getByText('save again to apply it')).toBeVisible();
    await expect(dialog.getByLabel('OPS-1 · Plan launch')).not.toBeChecked();
    expect(saves()).toHaveLength(3);
    await btn(page, 'Save prerequisites').click();
    await expect(dialog.getByText('Prerequisites saved')).toBeVisible();
    expect(saves()).toHaveLength(4);
    expect(saves()[3].body).toMatchObject({ expectedVersion: 3, requiresIssueIds: [] });
  },
);

test(
  'PC02-W1 save confirmations disappear when a background refresh shows another tab moved the issue on',
  { tag: '@mock-api' },
  async ({ page }, info) => {
    test.skip(info.project.name !== 'kit', 'Only the SvelteKit route uses the HTTP data source');
    const api = await planningApi(page);
    seedPlanning(api);
    // An unrelated running issue makes the workspace refresh in the background.
    seedSecondIssue(api, true);
    await page.goto('http://localhost:5173/#Project/OPS');
    await btn(page, /Plan launch/).click();
    const dialog = page.getByRole('dialog');
    const refreshed = async () => {
      const loads = api.projectLoads;
      api.issues[1].activeRun = false;
      await expect.poll(() => api.projectLoads, { timeout: 5000 }).toBeGreaterThan(loads);
    };

    // Prerequisites saved; another tab then changes the scope (same Backlog state, same set).
    await btn(page, 'Edit prerequisites').click();
    await dialog.getByLabel('OPS-2 · Book venue').check();
    await btn(page, 'Save prerequisites').click();
    const depsSaved = dialog.getByText('Prerequisites saved');
    await expect(depsSaved).toBeVisible();
    Object.assign(api.issues[0], {
      description: 'Changed elsewhere',
      scopeId: 'scope-elsewhere',
      version: api.issues[0].version + 1,
    });
    await refreshed();
    await expect(dialog.getByRole('region', { name: 'Current scope' })).toContainText(
      'Changed elsewhere',
    );
    expect(api.issues[0].status).toBe('backlog');
    await expect(depsSaved).toHaveCount(0);
    await tabAwayAndBack(page);
    await expect(depsSaved).toHaveCount(0);

    // Scope saved while the other issue runs again; another tab then authorizes it.
    api.issues[1].activeRun = true;
    await btn(page, 'Edit scope').click();
    await dialog.getByLabel('Scope acceptance criteria').fill('Venue confirmed');
    await btn(page, 'Save new scope').click();
    const scopeSaved = dialog.getByText('New scope saved');
    await expect(scopeSaved).toBeVisible();
    await tabAwayAndBack(page);
    await expect(scopeSaved).toBeVisible();
    Object.assign(api.issues[0], { status: 'todo', version: api.issues[0].version + 1 });
    await refreshed();
    await expect(dialog.getByText('Todo', { exact: true }).first()).toBeVisible();
    await expect(scopeSaved).toHaveCount(0);
    await tabAwayAndBack(page);
    await expect(scopeSaved).toHaveCount(0);
  },
);
