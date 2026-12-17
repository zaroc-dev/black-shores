import { test, expect, type Page, type Locator } from '@playwright/test';
// Issue scope editing, prerequisites and the issue overview against the real local API.
// Reuses the disposable PostgreSQL, API and proxy harness; the file name matches the `api`
// Playwright project. Response loss is injected by letting a write reach the real server and
// dropping only its response, so every commit, replay and refusal below is the server's own.
import { Harness } from './slice1-harness.ts';

const btn = (scope: Page | Locator, name: string | RegExp) =>
  scope.getByRole('button', { name, exact: typeof name === 'string' });

type ApiIssue = {
  id: string;
  key: string;
  title: string;
  description: string;
  acceptanceCriteria: string;
  scopeId: string;
  status: string;
  dependencyIds: string[];
  activeRun: boolean;
  version: number;
};

type Write = { path: string; body: Record<string, unknown> };

test.describe.serial('issue scope, prerequisites and overview against the real local API', () => {
  const harness = new Harness();
  let n = 0;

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

  // Direct API access, standing in for another tab or a test fixture. Never the UI under test.
  const get = async <T>(page: Page, path: string): Promise<T> => {
    const res = await page.request.get(harness.baseUrl + path);
    expect(res.status(), path).toBe(200);
    return (await res.json()) as T;
  };
  const post = async (page: Page, path: string, body: Record<string, unknown>) => {
    const res = await page.request.post(harness.baseUrl + path, {
      data: { idempotencyKey: `fixture-${++n}-${Date.now()}`, ...body },
    });
    return {
      status: res.status(),
      body: (await res.json().catch(() => ({}))) as Record<string, unknown>,
    };
  };
  const issue = (page: Page, id: string) => get<ApiIssue>(page, `/api/issues/${id}`);

  /** Creates a project and root issues through the API; returns the issues by key. */
  async function seed(
    page: Page,
    key: string,
    issues: { title: string; description?: string; acceptanceCriteria?: string }[],
  ): Promise<ApiIssue[]> {
    const made = await post(page, '/api/projects', {
      expectedVersion: 0,
      key,
      name: `Project ${key}`,
      description: '',
    });
    expect(made.status).toBe(200);
    let version = 1;
    const out: ApiIssue[] = [];
    for (const item of issues) {
      const res = await post(page, `/api/projects/${key}/issues`, {
        expectedVersion: version++,
        title: item.title,
        description: item.description ?? '',
        acceptanceCriteria: item.acceptanceCriteria ?? '',
        priority: 'medium',
        parentId: null,
      });
      expect(res.status).toBe(200);
      out.push(res.body.issue as ApiIssue);
    }
    return out;
  }

  /** Records every write the browser sends to a path pattern. */
  function record(page: Page, pattern: RegExp): Write[] {
    const writes: Write[] = [];
    page.on('request', (req) => {
      const path = new URL(req.url()).pathname;
      if (req.method() === 'POST' && pattern.test(path)) {
        writes.push({ path, body: req.postDataJSON() as Record<string, unknown> });
      }
    });
    return writes;
  }

  /** The next matching write reaches the real server and commits; only its response is lost. */
  async function loseNextResponse(page: Page, glob: string) {
    await page.route(
      glob,
      async (route) => {
        await route.fetch();
        await route.abort('connectionreset');
      },
      { times: 1 },
    );
  }

  /** Drives a fixture run to review, accepts its head and completes the issue via the API. */
  async function completeViaApi(page: Page, id: string) {
    let current = await issue(page, id);
    expect(
      (
        await post(page, `/api/issues/${id}/assign`, {
          expectedVersion: current.version,
          profileId: 'fake',
          scopeId: current.scopeId,
        })
      ).status,
    ).toBe(200);
    await expect.poll(async () => (await issue(page, id)).status, { timeout: 15000 }).toBe('in_review');
    const { artifacts } = await get<{ artifacts: { currentRevisionId: string }[] }>(
      page,
      `/api/issues/${id}/artifacts`,
    );
    current = await issue(page, id);
    expect(
      (
        await post(page, `/api/issues/${id}/reviews`, {
          expectedVersion: current.version,
          revisionId: artifacts[0].currentRevisionId,
          verdict: 'accept',
          feedback: '',
        })
      ).status,
    ).toBe(200);
    current = await issue(page, id);
    expect(
      (await post(page, `/api/issues/${id}/complete`, { expectedVersion: current.version })).status,
    ).toBe(200);
  }

  /** Loads the project board fresh from the API (a full reload) and opens one issue. */
  async function openIssue(page: Page, project: string, key: string) {
    await page.goto(`${harness.baseUrl}/#Project/${project}`);
    // A hash-only navigation keeps the page; reload so every read comes from the server.
    await page.reload();
    await btn(page, new RegExp(`^${key} `)).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog.getByRole('heading', { name: key, exact: true })).toBeVisible();
    const overview = btn(dialog, 'Overview');
    if (await overview.isVisible()) await overview.click();
    return dialog;
  }

  /** Like openIssue, but leaves the panel on whatever tab it opens with. */
  async function openAsIs(page: Page, project: string, key: string) {
    await page.goto(`${harness.baseUrl}/#Project/${project}`);
    await page.reload();
    await btn(page, new RegExp(`^${key} `)).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog.getByRole('heading', { name: key, exact: true })).toBeVisible();
    return dialog;
  }

  /** Runs the fixture specialist on an issue and waits until its result is in review. */
  async function runToReview(page: Page, id: string) {
    const current = await issue(page, id);
    expect(
      (
        await post(page, `/api/issues/${id}/assign`, {
          expectedVersion: current.version,
          profileId: 'fake',
          scopeId: current.scopeId,
        })
      ).status,
    ).toBe(200);
    await expect.poll(async () => (await issue(page, id)).status, { timeout: 15000 }).toBe('in_review');
  }

  test('scope edits replay a lost save, treat changed input as new, keep drafts on validation and stale errors, and persist', async ({
    page,
  }) => {
    const [first] = await seed(page, 'SCP', [
      { title: 'Write guide', description: 'First draft', acceptanceCriteria: 'Reviewed' },
    ]);
    const writes = record(page, /\/api\/issues\/[^/]+\/update$/);
    const dialog = await openIssue(page, 'SCP', 'SCP-1');
    const scope = dialog.getByRole('region', { name: 'Current scope' });
    await expect(scope).toContainText('Reviewed');

    // The editor explains the effect before anything is saved.
    await btn(dialog, 'Edit scope').click();
    await expect(dialog).toContainText('new immutable scope');
    await expect(dialog).toContainText('returns to Backlog');
    const criteria = dialog.getByLabel('Scope acceptance criteria');
    await criteria.fill('Reviewed by two people');

    // The save commits but its response is lost: the draft stays and the outcome is unknown.
    await loseNextResponse(page, '**/api/issues/*/update');
    await btn(dialog, 'Save new scope').click();
    await expect(dialog.getByRole('alert')).toContainText(/may have been saved|Network error/);
    await expect(criteria).toHaveValue('Reviewed by two people');
    const committed = await issue(page, first.id);
    expect(committed).toMatchObject({ acceptanceCriteria: 'Reviewed by two people', version: 2 });
    expect(committed.scopeId).not.toBe(first.scopeId);

    // Retrying resends the exact original command; the server replays it instead of re-applying.
    await btn(dialog, 'Save new scope').click();
    await expect(dialog.getByLabel('Scope acceptance criteria')).toHaveCount(0);
    await expect(dialog.getByRole('status').filter({ hasText: 'New scope saved' })).toBeVisible();
    expect(writes).toHaveLength(2);
    expect(writes[1].body).toEqual(writes[0].body);
    expect(writes[0].body).toMatchObject({
      expectedVersion: 1,
      scopeId: first.scopeId,
      title: 'Write guide',
      description: 'First draft',
      acceptanceCriteria: 'Reviewed by two people',
    });
    expect(await issue(page, first.id)).toMatchObject({ version: 2, scopeId: committed.scopeId });
    await expect(scope).toContainText('Reviewed by two people');

    // A changed edit is a new intent: new key, current version and current scope.
    await btn(dialog, 'Edit scope').click();
    await dialog.getByLabel('Scope acceptance criteria').fill('Reviewed by three people');
    await btn(dialog, 'Save new scope').click();
    await expect(scope).toContainText('Reviewed by three people');
    expect(writes).toHaveLength(3);
    expect(writes[2].body.idempotencyKey).not.toBe(writes[0].body.idempotencyKey);
    expect(writes[2].body).toMatchObject({ expectedVersion: 2, scopeId: committed.scopeId });
    const third = await issue(page, first.id);
    expect(third.version).toBe(3);

    // The server rejects an over-long title; nothing is saved and every field is kept.
    await btn(dialog, 'Edit scope').click();
    const longTitle = 'x'.repeat(201);
    await dialog.getByLabel('Scope title').fill(longTitle);
    await dialog.getByLabel('Scope description').fill('Kept description');
    await btn(dialog, 'Save new scope').click();
    await expect(dialog.getByRole('alert')).toContainText('rejected');
    await expect(dialog.getByLabel('Scope title')).toHaveValue(longTitle);
    await expect(dialog.getByLabel('Scope description')).toHaveValue('Kept description');
    expect((await issue(page, first.id)).version).toBe(3);
    await dialog.getByLabel('Scope title').fill('Write the guide');
    await btn(dialog, 'Save new scope').click();
    await expect(scope).toContainText('Kept description');
    expect((await issue(page, first.id)).version).toBe(4);

    // Another tab changes the scope while this draft is open: the stale save keeps the draft,
    // shows the newer scope, and only a deliberate second save replaces it.
    await btn(dialog, 'Edit scope').click();
    await dialog.getByLabel('Scope description').fill('Local draft');
    const before = await issue(page, first.id);
    expect(
      (
        await post(page, `/api/issues/${first.id}/update`, {
          expectedVersion: before.version,
          scopeId: before.scopeId,
          title: 'Write the guide',
          description: 'Changed elsewhere',
          acceptanceCriteria: 'Reviewed by three people',
        })
      ).status,
    ).toBe(200);
    await btn(dialog, 'Save new scope').click();
    await expect(dialog.getByRole('alert')).toContainText('changed elsewhere');
    await expect(dialog.getByLabel('Scope description')).toHaveValue('Local draft');
    await expect(scope).toContainText('Changed elsewhere');
    await expect(dialog).toContainText('save again to replace it');
    expect((await issue(page, first.id)).description).toBe('Changed elsewhere');
    await btn(dialog, 'Save new scope').click();
    await expect(scope).toContainText('Local draft');
    const finalWrite = writes.at(-1)!;
    expect(finalWrite.body).toMatchObject({ expectedVersion: 5, description: 'Local draft' });

    // Durable across an API restart and a reload.
    await harness.restartApi();
    const reopened = await openIssue(page, 'SCP', 'SCP-1');
    const persisted = reopened.getByRole('region', { name: 'Current scope' });
    await expect(persisted).toContainText('Write the guide');
    await expect(persisted).toContainText('Local draft');
    await expect(persisted).toContainText('Reviewed by three people');
    await expect(reopened).toContainText('Backlog');
  });

  test('prerequisites: lost save replays, cycles are refused, incomplete prerequisites block dispatch, and links navigate', async ({
    page,
  }) => {
    const [prep, build, publish] = await seed(page, 'DEP', [
      { title: 'Prepare data' },
      { title: 'Build report' },
      { title: 'Publish summary' },
    ]);
    const writes = record(page, /\/api\/issues\/[^/]+\/dependencies$/);
    let dialog = await openIssue(page, 'DEP', 'DEP-2');
    const prereqs = dialog.getByRole('region', { name: 'Prerequisites' });
    await expect(prereqs).toContainText('No prerequisites');

    await btn(dialog, 'Edit prerequisites').click();
    await expect(dialog).toContainText('keeps the current scope');
    await dialog.getByLabel('DEP-1 · Prepare data').check();
    await btn(dialog, 'Save prerequisites').click();
    await expect(dialog.getByRole('status').filter({ hasText: 'Prerequisites saved' })).toBeVisible();
    await expect(prereqs).toContainText('Waiting on 1 of 1');
    await expect(prereqs.getByRole('button', { name: /DEP-1/ })).toContainText('Backlog');
    expect(writes[0].body).toMatchObject({
      expectedVersion: 1,
      scopeId: build.scopeId,
      requiresIssueIds: [prep.id],
    });
    expect(Object.keys(writes[0].body).sort()).toEqual([
      'expectedVersion',
      'idempotencyKey',
      'requiresIssueIds',
      'scopeId',
    ]);
    // Dependency edits never change the scope.
    expect(await issue(page, build.id)).toMatchObject({ scopeId: build.scopeId, version: 2 });

    // Lost response: the selection stays and the retry resends the same command.
    await btn(dialog, 'Edit prerequisites').click();
    await dialog.getByLabel('DEP-3 · Publish summary').check();
    await loseNextResponse(page, '**/api/issues/*/dependencies');
    await btn(dialog, 'Save prerequisites').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    await expect(dialog.getByLabel('DEP-3 · Publish summary')).toBeChecked();
    await btn(dialog, 'Save prerequisites').click();
    await expect(prereqs).toContainText('Waiting on 2 of 2');
    expect(writes).toHaveLength(3);
    expect(writes[2].body).toEqual(writes[1].body);
    expect(await issue(page, build.id)).toMatchObject({ version: 3 });

    // Removing one is a new intent with a new key.
    await btn(dialog, 'Edit prerequisites').click();
    await dialog.getByLabel('DEP-3 · Publish summary').uncheck();
    await btn(dialog, 'Save prerequisites').click();
    await expect(prereqs).toContainText('Waiting on 1 of 1');
    expect(writes[3].body.idempotencyKey).not.toBe(writes[1].body.idempotencyKey);
    expect(writes[3].body).toMatchObject({ expectedVersion: 3, requiresIssueIds: [prep.id] });
    expect((await issue(page, build.id)).dependencyIds).toEqual([prep.id]);

    // Navigate to the prerequisite by its link; it lists what it is required by.
    await prereqs.getByRole('button', { name: /DEP-1/ }).click();
    await expect(dialog.getByRole('heading', { name: 'DEP-1', exact: true })).toBeVisible();
    await expect(dialog.getByRole('region', { name: 'Required by' })).toContainText('DEP-2');

    // A cycle is the server's call; the refusal is shown and the selection kept.
    await btn(dialog, 'Edit prerequisites').click();
    await dialog.getByLabel('DEP-2 · Build report').check();
    await btn(dialog, 'Save prerequisites').click();
    await expect(dialog.getByRole('alert')).toContainText('cycle');
    await expect(dialog.getByLabel('DEP-2 · Build report')).toBeChecked();
    expect((await issue(page, prep.id)).dependencyIds).toEqual([]);
    await btn(dialog, 'Cancel prerequisite edit').click();

    // Back to DEP-2: authorizing or starting work is refused by the server while DEP-1 is open.
    await dialog
      .getByRole('region', { name: 'Required by' })
      .getByRole('button', { name: /DEP-2/ })
      .click();
    await expect(dialog.getByRole('heading', { name: 'DEP-2', exact: true })).toBeVisible();
    await btn(dialog, 'Authorize and queue').click();
    await expect(dialog.getByRole('alert')).toContainText('Prerequisites are not done');
    await btn(dialog, /Assign Demo specialist and start/).click();
    await expect(dialog.getByRole('alert')).toContainText('Prerequisites are not done');
    expect(await issue(page, build.id)).toMatchObject({ status: 'backlog', activeRun: false });
    expect((await get<{ run: unknown }>(page, `/api/issues/${build.id}/run`)).run).toBeNull();
    await btn(page, 'Close panel').click();
    await expect(btn(page, /^DEP-2 /)).toContainText('Waiting on 1');
    expect((await issue(page, publish.id)).dependencyIds).toEqual([]);

    // Once the prerequisite is done, the same authorization succeeds.
    await completeViaApi(page, prep.id);
    dialog = await openIssue(page, 'DEP', 'DEP-2');
    const after = dialog.getByRole('region', { name: 'Prerequisites' });
    await expect(after).toContainText('All prerequisites are done');
    await expect(after.getByRole('button', { name: /DEP-1/ })).toContainText('Done');
    await btn(dialog, 'Authorize and queue').click();
    await expect(dialog.getByText('Todo', { exact: true }).first()).toBeVisible();
    expect((await issue(page, build.id)).status).toBe('todo');

    // Durable across an API restart and a reload.
    await harness.restartApi();
    dialog = await openIssue(page, 'DEP', 'DEP-2');
    await expect(dialog.getByRole('region', { name: 'Prerequisites' })).toContainText('Prepare data');
  });

  test('a new material scope invalidates an earlier acceptance until a new revision is accepted', async ({
    page,
  }) => {
    const [item] = await seed(page, 'SCO', [
      { title: 'Shopping list', description: 'Weekly basics', acceptanceCriteria: 'Lists prices' },
    ]);
    let dialog = await openIssue(page, 'SCO', 'SCO-1');
    await btn(dialog, /Assign Demo specialist and start/).click();
    await expect(dialog.getByText('In review', { exact: true }).first()).toBeVisible({ timeout: 15000 });
    await btn(dialog, 'Accept revision').click();
    await expect(btn(dialog, 'Complete issue')).toBeVisible();

    // Material edit: new scope, back to Backlog, and the earlier acceptance no longer completes.
    await btn(dialog, 'Overview').click();
    await btn(dialog, 'Edit scope').click();
    await dialog.getByLabel('Scope acceptance criteria').fill('Lists unit prices');
    await btn(dialog, 'Save new scope').click();
    await expect(dialog.getByText('Backlog', { exact: true }).first()).toBeVisible();
    await expect(btn(dialog, 'Complete issue')).toHaveCount(0);
    await expect(dialog).toContainText('no longer completes the issue');
    const edited = await issue(page, item.id);
    expect(edited.scopeId).not.toBe(item.scopeId);
    expect(
      (await post(page, `/api/issues/${item.id}/complete`, { expectedVersion: edited.version })).status,
    ).toBe(409);
    // History is retained.
    await expect(dialog.getByLabel('Revision')).toContainText('v1 · Accepted');

    // Reopened in planning, the panel leads with the current scope, not the old accepted preview.
    dialog = await openAsIs(page, 'SCO', 'SCO-1');
    await expect(dialog.getByRole('region', { name: 'Current scope' })).toContainText(
      'Lists unit prices',
    );
    await expect(dialog.locator('iframe.html-frame')).toHaveCount(0);

    // A new run under the new scope produces v2, which needs its own acceptance.
    await btn(dialog, /Assign Demo specialist and start/).click();
    await expect(dialog.getByText('In review', { exact: true }).first()).toBeVisible({ timeout: 15000 });
    const reviewed = await issue(page, item.id);
    const blocked = await post(page, `/api/issues/${item.id}/complete`, {
      expectedVersion: reviewed.version,
    });
    expect(blocked).toMatchObject({ status: 409, body: { error: 'completion_blocked' } });
    await expect(btn(dialog, 'Complete issue')).toHaveCount(0);
    // The earlier accepted v1 stays explained as history while v2 awaits review.
    await expect(dialog).toContainText('only the head revision');
    await dialog.getByLabel('Revision').selectOption({ label: 'v1 · Accepted' });
    await btn(dialog, /^Preview$/).click();
    await expect(dialog).toContainText('Earlier revision, kept as history');
    await dialog.getByLabel('Revision').selectOption({ label: 'v2 · Pending' });
    await btn(dialog, 'Accept revision').click();
    await btn(dialog, 'Complete issue').click();
    await expect.poll(async () => (await issue(page, item.id)).status).toBe('done');
    dialog = await openIssue(page, 'SCO', 'SCO-1');
    await btn(dialog, /^Preview$/).click();
    await expect(dialog.getByLabel('Revision')).toContainText('v1 · Accepted');
    await expect(dialog.getByLabel('Revision')).toContainText('v2 · Accepted');
  });

  test('a replayed scope save whose issue was authorized elsewhere reports divergence, keeps the draft and needs a fresh command', async ({
    page,
  }) => {
    const [item] = await seed(page, 'DIV', [{ title: 'Plan trip', description: 'Dates' }]);
    const writes = record(page, /\/api\/issues\/[^/]+\/update$/);
    const dialog = await openIssue(page, 'DIV', 'DIV-1');
    await btn(dialog, 'Edit scope').click();
    await dialog.getByLabel('Scope description').fill('Dates and budget');
    await loseNextResponse(page, '**/api/issues/*/update');
    await btn(dialog, 'Save new scope').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    const committed = await issue(page, item.id);
    expect(committed).toMatchObject({ description: 'Dates and budget', status: 'backlog', version: 2 });

    // Another tab authorizes the committed scope: same text and scope, later state.
    expect(
      (
        await post(page, `/api/issues/${item.id}/move`, {
          expectedVersion: 2,
          status: 'todo',
          nextSiblingId: null,
          action: 'authorize',
          scopeId: committed.scopeId,
        })
      ).status,
    ).toBe(200);

    // The retry replays the original receipt, which no longer describes the issue.
    await btn(dialog, 'Save new scope').click();
    await expect(dialog.getByRole('alert')).toContainText('changed elsewhere');
    await expect(dialog.getByLabel('Scope description')).toHaveValue('Dates and budget');
    await expect(dialog.getByText('New scope saved')).toHaveCount(0);
    expect(writes).toHaveLength(2);
    expect(writes[1].body).toEqual(writes[0].body);
    expect(await issue(page, item.id)).toMatchObject({
      status: 'todo',
      version: 3,
      scopeId: committed.scopeId,
    });
    // The current scope already reads as the draft, so nothing new can be saved: the notice says
    // so, offers a field change or Cancel, and never promises a save that is disabled. Nor does
    // it claim a newer scope arose elsewhere: the only new scope is this draft's own commit.
    await expect(btn(dialog, 'Save new scope')).toBeDisabled();
    await expect(dialog).toContainText('already matches your draft');
    await expect(dialog).toContainText('Change a field to save a new scope, or Cancel');
    await expect(dialog).not.toContainText(/save again/i);
    await expect(dialog.getByRole('alert')).not.toContainText(/save again/i);
    await expect(dialog).not.toContainText('newer scope');
    expect(writes).toHaveLength(2);
    expect(await issue(page, item.id)).toMatchObject({
      status: 'todo',
      version: 3,
      scopeId: committed.scopeId,
      description: 'Dates and budget',
    });

    // Only a deliberate, changed save writes again, against the current version and scope.
    await dialog.getByLabel('Scope description').fill('Dates, budget and hotel');
    await btn(dialog, 'Save new scope').click();
    await expect(dialog.getByText('New scope saved')).toBeVisible();
    expect(writes).toHaveLength(3);
    expect(writes[2].body.idempotencyKey).not.toBe(writes[0].body.idempotencyKey);
    expect(writes[2].body).toMatchObject({ expectedVersion: 3, scopeId: committed.scopeId });
    expect(await issue(page, item.id)).toMatchObject({
      status: 'backlog',
      version: 4,
      description: 'Dates, budget and hotel',
    });

    // An ordinary stale save whose text another tab already saved: refused, nothing to save.
    await btn(dialog, 'Edit scope').click();
    await dialog.getByLabel('Scope description').fill('Dates only');
    const current = await issue(page, item.id);
    expect(
      (
        await post(page, `/api/issues/${item.id}/update`, {
          expectedVersion: current.version,
          scopeId: current.scopeId,
          title: 'Plan trip',
          description: 'Dates only',
          acceptanceCriteria: '',
        })
      ).status,
    ).toBe(200);
    const same = await issue(page, item.id);
    await btn(dialog, 'Save new scope').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    expect(writes).toHaveLength(4);
    expect(writes[3].body).toMatchObject({ expectedVersion: 4, description: 'Dates only' });
    await expect(dialog.getByLabel('Scope description')).toHaveValue('Dates only');
    await expect(btn(dialog, 'Save new scope')).toBeDisabled();
    await expect(dialog).toContainText('already matches your draft');
    await expect(dialog).not.toContainText(/save again/i);
    await expect(dialog).not.toContainText('newer scope');
    expect(await issue(page, item.id)).toEqual(same);
    await btn(dialog, 'Cancel scope edit').click();
    await expect(dialog.getByLabel('Scope description')).toHaveCount(0);
    expect(writes).toHaveLength(4);
    expect(await issue(page, item.id)).toEqual(same);
  });

  test('a replayed prerequisite save after the scope changed away and back reports divergence and keeps the selection', async ({
    page,
  }) => {
    const [first, second] = await seed(page, 'DVD', [
      { title: 'Book flights', description: 'Economy' },
      { title: 'Book hotel', description: 'Near the centre' },
    ]);
    const writes = record(page, /\/api\/issues\/[^/]+\/dependencies$/);
    const dialog = await openIssue(page, 'DVD', 'DVD-2');
    await btn(dialog, 'Edit prerequisites').click();
    await dialog.getByLabel('DVD-1 · Book flights').check();
    await loseNextResponse(page, '**/api/issues/*/dependencies');
    await btn(dialog, 'Save prerequisites').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    expect(await issue(page, second.id)).toMatchObject({ dependencyIds: [first.id], version: 2 });

    // Elsewhere the scope text changes away and back: same text and prerequisites, new scope.
    for (const [version, description] of [
      [2, 'Anywhere'],
      [3, 'Near the centre'],
    ] as const) {
      const now = await issue(page, second.id);
      expect(
        (
          await post(page, `/api/issues/${second.id}/update`, {
            expectedVersion: version,
            scopeId: now.scopeId,
            title: 'Book hotel',
            description,
            acceptanceCriteria: '',
          })
        ).status,
      ).toBe(200);
    }
    const reverted = await issue(page, second.id);
    expect(reverted).toMatchObject({ description: 'Near the centre', version: 4 });
    expect(reverted.scopeId).not.toBe(second.scopeId);

    await btn(dialog, 'Save prerequisites').click();
    await expect(dialog.getByRole('alert')).toContainText('changed elsewhere');
    await expect(dialog.getByLabel('DVD-1 · Book flights')).toBeChecked();
    await expect(dialog.getByText('Prerequisites saved')).toHaveCount(0);
    expect(writes).toHaveLength(2);
    expect(writes[1].body).toEqual(writes[0].body);
    expect((await issue(page, second.id)).version).toBe(4);
    // The current prerequisites already equal the selection: no save is possible or promised.
    await expect(btn(dialog, 'Save prerequisites')).toBeDisabled();
    await expect(dialog).toContainText('already match your selection');
    await expect(dialog).toContainText('Change the selection to save new prerequisites, or Cancel');
    await expect(dialog).not.toContainText(/save again/i);
    await expect(dialog.getByRole('alert')).not.toContainText(/save again/i);
    expect(writes).toHaveLength(2);
    expect(await issue(page, second.id)).toMatchObject({
      version: 4,
      scopeId: reverted.scopeId,
      dependencyIds: [first.id],
    });

    await dialog.getByLabel('DVD-1 · Book flights').uncheck();
    await btn(dialog, 'Save prerequisites').click();
    await expect(dialog.getByText('Prerequisites saved')).toBeVisible();
    expect(writes).toHaveLength(3);
    expect(writes[2].body.idempotencyKey).not.toBe(writes[0].body.idempotencyKey);
    expect(writes[2].body).toMatchObject({
      expectedVersion: 4,
      scopeId: reverted.scopeId,
      requiresIssueIds: [],
    });
    expect(await issue(page, second.id)).toMatchObject({ dependencyIds: [], version: 5 });

    // An ordinary stale save whose selection another tab already saved: refused, nothing to save.
    await btn(dialog, 'Edit prerequisites').click();
    await dialog.getByLabel('DVD-1 · Book flights').check();
    const current = await issue(page, second.id);
    expect(
      (
        await post(page, `/api/issues/${second.id}/dependencies`, {
          expectedVersion: current.version,
          scopeId: current.scopeId,
          requiresIssueIds: [first.id],
        })
      ).status,
    ).toBe(200);
    const same = await issue(page, second.id);
    expect(same).toMatchObject({ dependencyIds: [first.id], version: 6 });
    await btn(dialog, 'Save prerequisites').click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    expect(writes).toHaveLength(4);
    expect(writes[3].body).toMatchObject({ expectedVersion: 5, requiresIssueIds: [first.id] });
    await expect(dialog.getByLabel('DVD-1 · Book flights')).toBeChecked();
    await expect(btn(dialog, 'Save prerequisites')).toBeDisabled();
    await expect(dialog).toContainText('already match your selection');
    await expect(dialog).not.toContainText(/save again/i);
    expect(await issue(page, second.id)).toEqual(same);
    await btn(dialog, 'Cancel prerequisite edit').click();
    await expect(dialog.getByLabel('DVD-1 · Book flights')).toHaveCount(0);
    expect(writes).toHaveLength(4);
    expect(await issue(page, second.id)).toEqual(same);
  });

  test('a prerequisite-only edit and a cancellation explain historical acceptance without claiming a scope change', async ({
    page,
  }) => {
    const [item] = await seed(page, 'HIS', [{ title: 'Pack list' }, { title: 'Weather check' }]);
    await runToReview(page, item.id);
    const { artifacts } = await get<{ artifacts: { currentRevisionId: string }[] }>(
      page,
      `/api/issues/${item.id}/artifacts`,
    );
    const inReview = await issue(page, item.id);
    expect(
      (
        await post(page, `/api/issues/${item.id}/reviews`, {
          expectedVersion: inReview.version,
          revisionId: artifacts[0].currentRevisionId,
          verdict: 'accept',
          feedback: '',
        })
      ).status,
    ).toBe(200);

    let dialog = await openIssue(page, 'HIS', 'HIS-1');
    await btn(dialog, 'Edit prerequisites').click();
    await dialog.getByLabel('HIS-2 · Weather check').check();
    await btn(dialog, 'Save prerequisites').click();
    await expect(dialog.getByText('Prerequisites saved')).toBeVisible();
    await expect(dialog).toContainText('title, description and acceptance criteria are unchanged');
    await expect(dialog).toContainText('no longer completes the issue');
    await expect(dialog).not.toContainText('current scope:');
    await expect(dialog).not.toContainText('previous scope');
    const edited = await issue(page, item.id);
    expect(edited).toMatchObject({ status: 'backlog', scopeId: inReview.scopeId });

    // Reopened in Backlog, the panel opens on Overview.
    dialog = await openAsIs(page, 'HIS', 'HIS-1');
    await expect(dialog.getByRole('region', { name: 'Current scope' })).toBeVisible();

    // Cancelled keeps the accepted revision as history and still says it does not complete.
    expect(
      (
        await post(page, `/api/issues/${item.id}/move`, {
          expectedVersion: edited.version,
          status: 'cancelled',
          nextSiblingId: null,
          action: 'cancel',
          scopeId: edited.scopeId,
        })
      ).status,
    ).toBe(200);
    dialog = await openAsIs(page, 'HIS', 'HIS-1');
    await expect(dialog.getByRole('region', { name: 'Current scope' })).toBeVisible();
    await expect(dialog).toContainText('no longer completes the issue');
    await btn(dialog, /^Preview$/).click();
    await expect(dialog).toContainText('Accepted before the issue left review');
  });

  test('save confirmations disappear once the issue moves on in the same panel, including after tab switches', async ({
    page,
  }) => {
    const [scoped, gated, done] = await seed(page, 'EFF', [
      { title: 'Draft agenda' },
      { title: 'Send invites' },
      { title: 'Book room' },
    ]);
    await completeViaApi(page, done.id);
    const tabAwayAndBack = async (dialog: Locator) => {
      await btn(dialog, 'Discussion').click();
      await btn(dialog, 'Overview').click();
    };

    // Scope saved: the confirmation describes the saved Backlog state ...
    let dialog = await openIssue(page, 'EFF', 'EFF-1');
    await btn(dialog, 'Edit scope').click();
    await dialog.getByLabel('Scope acceptance criteria').fill('Covers every session');
    await btn(dialog, 'Save new scope').click();
    const scopeSaved = dialog.getByText('New scope saved');
    await expect(scopeSaved).toBeVisible();
    // ... until the owner authorizes it in the same panel; then it no longer applies.
    await btn(dialog, 'Authorize and queue').click();
    await expect.poll(async () => (await issue(page, scoped.id)).status).toBe('todo');
    await expect(dialog.getByText('Todo', { exact: true }).first()).toBeVisible();
    await expect(scopeSaved).toHaveCount(0);
    await tabAwayAndBack(dialog);
    await expect(scopeSaved).toHaveCount(0);

    // Starting a run and reaching review never resurrects it either.
    await btn(dialog, /Assign Demo specialist and start/).click();
    await expect(dialog.getByText('In review', { exact: true }).first()).toBeVisible({
      timeout: 15000,
    });
    await btn(dialog, 'Overview').click();
    await expect(scopeSaved).toHaveCount(0);
    expect((await issue(page, scoped.id)).status).toBe('in_review');

    // Prerequisites saved on a done prerequisite: same-scope confirmation, then authorize.
    dialog = await openIssue(page, 'EFF', 'EFF-2');
    await btn(dialog, 'Edit prerequisites').click();
    await dialog.getByLabel('EFF-3 · Book room').check();
    await btn(dialog, 'Save prerequisites').click();
    const depsSaved = dialog.getByText('Prerequisites saved');
    await expect(depsSaved).toBeVisible();
    await tabAwayAndBack(dialog);
    await expect(depsSaved).toBeVisible();
    await btn(dialog, 'Authorize and queue').click();
    await expect.poll(async () => (await issue(page, gated.id)).status).toBe('todo');
    await expect(depsSaved).toHaveCount(0);
    await tabAwayAndBack(dialog);
    await expect(depsSaved).toHaveCount(0);
  });

  test('active runs and archived projects lock scope and prerequisites with a reason; narrow screens stay usable', async ({
    page,
  }) => {
    const [running, other] = await seed(page, 'GRD', [{ title: 'Long task' }, { title: 'Second task' }]);
    let dialog = await openIssue(page, 'GRD', 'GRD-1');
    await btn(dialog, /Assign Demo specialist and start/).click();
    await expect(dialog).toContainText('locked while a run is active');
    await expect(btn(dialog, 'Overview')).toBeVisible();
    await btn(dialog, 'Overview').click();
    await expect(btn(dialog, 'Edit scope')).toBeDisabled();
    await expect(btn(dialog, 'Edit prerequisites')).toBeDisabled();
    await expect
      .poll(async () => (await issue(page, running.id)).activeRun, { timeout: 15000 })
      .toBe(false);

    // Archive elsewhere; after reload the controls explain why they are unavailable.
    const project = await get<{ version: number }>(page, '/api/projects/GRD');
    expect(
      (await post(page, '/api/projects/GRD/archive', { expectedVersion: project.version })).status,
    ).toBe(200);
    dialog = await openIssue(page, 'GRD', 'GRD-2');
    await expect(dialog).toContainText('Restore it to edit scope or prerequisites');
    await expect(btn(dialog, 'Edit scope')).toBeDisabled();
    await expect(btn(dialog, 'Edit prerequisites')).toBeDisabled();
    const archived = await issue(page, other.id);
    expect(
      (
        await post(page, `/api/issues/${other.id}/update`, {
          expectedVersion: archived.version,
          scopeId: archived.scopeId,
          title: 'Changed',
          description: '',
          acceptanceCriteria: '',
        })
      ).body,
    ).toEqual({ error: 'archived_project' });

    // Restore, then plan on a phone-sized screen without horizontal overflow.
    const restored = await get<{ version: number }>(page, '/api/projects/GRD');
    expect(
      (await post(page, '/api/projects/GRD/restore', { expectedVersion: restored.version })).status,
    ).toBe(200);
    await page.setViewportSize({ width: 390, height: 844 });
    dialog = await openIssue(page, 'GRD', 'GRD-2');
    await btn(dialog, 'Edit scope').click();
    await dialog.getByLabel('Scope acceptance criteria').fill('Works on a phone');
    const fits = async () =>
      dialog.evaluate((el) => el.scrollWidth <= el.clientWidth + 1 && document.body.scrollWidth <= 390);
    expect(await fits()).toBe(true);
    await btn(dialog, 'Save new scope').click();
    await expect(dialog.getByRole('region', { name: 'Current scope' })).toContainText(
      'Works on a phone',
    );
    await btn(dialog, 'Edit prerequisites').click();
    await dialog.getByLabel('GRD-1 · Long task').check();
    expect(await fits()).toBe(true);
    await btn(dialog, 'Save prerequisites').click();
    await expect(dialog.getByRole('region', { name: 'Prerequisites' })).toContainText('Long task');
    expect(await fits()).toBe(true);
  });
});
