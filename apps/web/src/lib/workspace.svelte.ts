import {
  emptyWorkspaceData,
  revision,
  seed,
  thread,
  type Issue,
  type Project,
  type Stage,
  type WorkspaceData,
} from './fixtures';
import { apiMoveAction, boardMove } from './boardMoves';
import {
  ConflictError,
  DataSourceError,
  ValidationError,
  newIdempotencyKey,
  type DataSource,
  type ReviewVerdict,
} from './dataSource';
import { createLocalDataSource, LocalDataSource, storageKey } from './localDataSource';

export { storageKey };

const fallbackProject: Project = {
  key: '',
  name: 'Project',
  about: '',
  epics: [],
  intake: false,
  mentions: false,
  delivery: 'Manual review',
  pinned: true,
  version: 1,
};

export class Workspace {
  readonly source: DataSource;
  readonly isHttp: boolean;
  data = $state<WorkspaceData>(seed());
  view = $state('Home');
  project = $state('WEB');
  tab = $state('Board');
  nav = $state(false);
  drawer = $state('');
  item = $state('');
  issueDraft = $state('');
  pendingAssignee = $state('');
  selected = $state(0);
  decision = $state('');
  conversation = $state('');
  notice = $state('');
  conflict = $state('');
  loadError = $state('');
  ready = $state('Standalone');
  stale = $state(false);
  loading = $state(false);
  busy = $state(false);

  current = $derived(
    this.data.projects.find((p) => p.key === this.project) ?? this.data.projects[0] ?? fallbackProject,
  );
  pending = $derived(this.data.pending.filter((d) => !d.resolved));
  chat = $derived(
    this.data.threads.find((t) => t.id === (this.conversation || this.data.primary)) ??
      this.data.threads[0] ??
      thread('primary', 'Primary conversation'),
  );
  outputs = $derived(
    this.data.feed.map((key) => this.findOptional(key)).filter((i): i is Issue => Boolean(i)),
  );

  private lastTimer: ReturnType<typeof setTimeout> | undefined;
  private pollTimer: ReturnType<typeof setInterval> | undefined;
  private polling = false;
  private destroyed = false;

  constructor(source?: DataSource) {
    this.source = source ?? createLocalDataSource();
    this.isHttp = this.source.kind === 'http';
    if (this.isHttp) {
      this.data = emptyWorkspaceData();
      this.ready = 'Connecting…';
      this.loading = true;
    } else if (this.source instanceof LocalDataSource) {
      this.source.attach(this.data);
    }
  }

  attachLocal(data: WorkspaceData) {
    this.data = data;
    if (this.source instanceof LocalDataSource) {
      this.source.attach(this.data);
    }
  }

  findOptional(key: string): Issue | undefined {
    return this.data.issues.find((i) => i.key === key || i.id === key);
  }

  find(key: string): Issue {
    return this.findOptional(key)!;
  }

  projectFor(key: string): Project {
    const projectKey = key.includes('-') ? key.split('-')[0] : key;
    return (
      this.data.projects.find((p) => p.key === projectKey) ?? {
        ...fallbackProject,
        key: projectKey,
        name: projectKey || 'Project',
      }
    );
  }

  toast(text: string) {
    this.notice = text;
    clearTimeout(this.lastTimer);
    this.lastTimer = setTimeout(() => (this.notice = ''), 4200);
  }

  clearConflict() {
    this.conflict = '';
  }

  destroy() {
    this.destroyed = true;
    clearTimeout(this.lastTimer);
    this.stopPolling();
  }

  async init() {
    if (!this.isHttp) {
      this.ready = await this.source.checkReady();
      return;
    }
    this.loading = true;
    this.loadError = '';
    try {
      const [readyText] = await Promise.all([this.source.checkReady(), this.refresh()]);
      this.ready = readyText;
      this.route();
    } catch (err) {
      this.loadError = err instanceof Error ? err.message : 'Unable to load workspace from local API.';
      this.ready = 'API unreachable';
    } finally {
      this.loading = false;
    }
  }

  async refresh(options: { selectLatestFor?: string } = {}) {
    if (!this.isHttp) return;
    const prevShowWaves = this.data.showWaves;
    const prevContext = this.data.context;
    const next = await this.source.loadWorkspace();
    next.showWaves = prevShowWaves;
    next.context = next.projects.some((p) => p.key === prevContext) ? prevContext : '';

    // Preserve any known run progress until the next run poll resolves.
    const prevRunById = new Map(this.data.issues.map((i) => [i.id, i.run ?? null]));
    for (const item of next.issues) {
      if (item.activeRun && prevRunById.has(item.id)) {
        item.run = prevRunById.get(item.id) ?? null;
      }
    }

    this.data = next;
    this.loadError = '';
    if (!this.data.projects.some((p) => p.key === this.project) && this.data.projects[0]) {
      this.project = this.data.projects[0].key;
    }

    if (this.item) {
      const openIssue = this.findOptional(this.item);
      if (openIssue) {
        if (options.selectLatestFor === openIssue.key || options.selectLatestFor === openIssue.id) {
          this.selected = Math.max(0, openIssue.revisions.length - 1);
        } else if (this.selected >= openIssue.revisions.length) {
          this.selected = Math.max(0, openIssue.revisions.length - 1);
        }
      }
    }

    await this.fetchActiveRuns();
    this.syncPolling();
  }

  private async fetchActiveRuns() {
    if (!this.isHttp) return;
    const active = this.data.issues.filter((i) => i.activeRun);
    if (!active.length) return;
    await Promise.all(
      active.map(async (item) => {
        try {
          const run = await this.source.loadIssueRun(item.id);
          item.run = run;
        } catch {
          // Ignore transient poll errors; next tick retries.
        }
      }),
    );
  }

  private syncPolling() {
    if (!this.isHttp || this.destroyed) return;
    const hasActive = this.data.issues.some((i) => i.activeRun);
    if (hasActive && !this.pollTimer) {
      this.pollTimer = setInterval(() => {
        void this.pollActiveRuns();
      }, 500);
    } else if (!hasActive && this.pollTimer) {
      this.stopPolling();
    }
  }

  private stopPolling() {
    if (this.pollTimer) {
      clearInterval(this.pollTimer);
      this.pollTimer = undefined;
    }
  }

  private async pollActiveRuns() {
    if (!this.isHttp || this.polling || this.destroyed) return;
    const active = this.data.issues.filter((i) => i.activeRun);
    if (!active.length) {
      this.stopPolling();
      return;
    }
    this.polling = true;
    try {
      let finishedKey: string | undefined;
      for (const item of active) {
        try {
          const [latestIssue, run] = await Promise.all([
            this.source.loadIssue(item.id),
            this.source.loadIssueRun(item.id),
          ]);
          item.run = run;
          if (!latestIssue || !latestIssue.activeRun) {
            finishedKey = item.key;
          }
        } catch {
          // Server may be restarting; keep polling cleanly.
        }
      }
      if (finishedKey) {
        await this.refresh({ selectLatestFor: finishedKey });
      }
    } finally {
      this.polling = false;
    }
  }

  async loadFileText(url: string): Promise<string> {
    return this.source.loadRevisionFileText(url);
  }

  private async runMutation<T>(fn: () => Promise<T>): Promise<T | undefined> {
    if (this.busy || this.stale) return undefined;
    this.busy = true;
    this.conflict = '';
    try {
      return await fn();
    } catch (err) {
      if (err instanceof ConflictError) {
        this.conflict = err.message;
        this.toast(err.message);
        if (this.isHttp) {
          try {
            await this.refresh();
          } catch {
            // Leave conflict message visible even if refresh fails.
          }
        }
        return undefined;
      }
      if (err instanceof ValidationError || err instanceof DataSourceError) {
        this.conflict = err.message;
        this.toast(err.message);
        return undefined;
      }
      throw err;
    } finally {
      this.busy = false;
    }
  }

  route() {
    const [name, key, tab] = location.hash.slice(1).split('/');
    this.view = name?.replaceAll('-', ' ') || 'Home';
    if (this.view === 'Home') this.conversation = '';
    if (this.view === 'Project') {
      if (this.data.projects.length && !this.data.projects.some((p) => p.key === key)) {
        this.view = 'Projects';
        return;
      }
      if (key) this.project = key;
      this.tab = tab || 'Board';
    }
    if (this.view === 'Conversation')
      this.conversation = this.data.threads.find((t) => t.id === key)?.id || '';
    this.drawer = '';
    this.conflict = '';
  }

  go(view: string, key = '', tab = '') {
    if (view === 'Inbox') {
      this.inbox();
      return;
    }
    if (view === 'Shorekeeper' || view === this.data.coordinatorName) view = 'Conversation';
    if (view === 'Home') this.conversation = '';
    if (typeof window !== 'undefined' && window.innerWidth < 900) this.nav = false;
    const hash = [view.replaceAll(' ', '-'), key, tab].filter(Boolean).join('/');
    location.hash = hash;
    this.route();
  }

  inbox(key = '') {
    this.decision = key;
    this.drawer = 'Inbox';
  }

  review(key: string, version?: number) {
    this.item = key;
    this.conflict = '';
    const found = this.findOptional(key);
    this.selected = version ?? Math.max(0, (found?.revisions.length ?? 1) - 1);
    this.drawer = 'Review';
    if (this.isHttp && found?.activeRun) {
      void this.fetchActiveRuns();
      this.syncPolling();
    }
  }

  async create(
    project: string,
    title: string,
    agent: string,
    parent = '',
    priority = 'Medium',
    description = '',
    epic = '',
    criteria = '',
  ): Promise<Issue | undefined> {
    const projectObj = this.data.projects.find((p) => p.key === project);
    const parentObj = parent ? this.findOptional(parent) : undefined;
    return this.runMutation(async () => {
      const created = await this.source.createIssue({
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: projectObj?.version ?? 1,
        projectKey: project,
        title,
        description,
        acceptanceCriteria: criteria,
        priority,
        parentId: parentObj?.id ?? null,
        parentKey: parent,
        epic,
        agent,
      });
      if (this.isHttp) {
        this.pendingAssignee = agent;
        await this.refresh();
        return this.findOptional(created.key) ?? created;
      }
      return this.findOptional(created.key) ?? created;
    });
  }

  moveOption(i: Issue, target: Stage) {
    return boardMove(
      i,
      target,
      this.pending.some((d) => !d.readOnly && d.key === i.key),
      this.data.issues.some((c) => c.parent === i.key && c.state !== 'Done'),
      this.isHttp,
    );
  }

  async setPriority(i: Issue, priority: string): Promise<boolean> {
    if (i.priority === priority) return true;
    const result = await this.runMutation(async () => {
      await this.source.setPriority({
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: i.version,
        issueId: i.id,
        issueKey: i.key,
        priority,
      });
      if (this.isHttp) await this.refresh();
      return true;
    });
    return Boolean(result);
  }

  async assign(i: Issue, profileId: string, profileName?: string): Promise<boolean> {
    const profile = this.data.agents.find((a) => a.id === profileId || a.name === profileId);
    const resolvedId = profile?.id ?? profileId;
    const resolvedName = profileName ?? profile?.name ?? profileId;
    const result = await this.runMutation(async () => {
      await this.source.assignIssue({
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: i.version,
        issueId: i.id,
        issueKey: i.key,
        profileId: resolvedId,
        profileName: resolvedName,
        scopeId: i.scopeId,
      });
      this.pendingAssignee = '';
      if (this.isHttp) {
        await this.refresh();
        this.toast(`Assigned ${resolvedName}. Fixture run started.`);
      }
      return true;
    });
    return Boolean(result);
  }

  async move(i: Issue, target: Stage, before?: string, reason?: string): Promise<boolean> {
    if (this.stale || this.busy) return false;
    const option = this.moveOption(i, target);
    if (option.error !== undefined) {
      this.toast(option.error);
      return false;
    }
    if (this.isHttp) {
      if (target === 'Done') {
        return this.complete(i);
      }
      if (target === 'In progress') {
        const profileId = i.assigneeId ?? this.data.agents.find((a) => a.name === i.agent)?.id;
        if (!profileId) {
          this.toast('Choose an assignee in Overview first.');
          return false;
        }
        return this.assign(i, profileId, i.agent);
      }
      const action = apiMoveAction(i.state, target);
      if (!action) {
        this.toast('That transition is not supported directly from the board.');
        return false;
      }
      const beforeIssue = before ? this.findOptional(before) : undefined;
      const result = await this.runMutation(async () => {
        await this.source.moveIssue({
          idempotencyKey: newIdempotencyKey(),
          expectedVersion: i.version,
          issueId: i.id,
          issueKey: i.key,
          status: target,
          nextSiblingId: beforeIssue?.id ?? null,
          beforeKey: before,
          action,
          scopeId: i.scopeId,
          reason,
        });
        await this.refresh();
        return true;
      });
      return Boolean(result);
    }

    const result = await this.runMutation(async () => {
      await this.source.moveIssue({
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: i.version,
        issueId: i.id,
        issueKey: i.key,
        status: target,
        nextSiblingId: before ?? null,
        beforeKey: before,
        action: apiMoveAction(i.state, target) ?? 'reorder',
        scopeId: i.scopeId,
        reason,
      });
      return true;
    });
    return Boolean(result);
  }

  submit(i: Issue, detail = '') {
    if (this.isHttp) return;
    if (i.state !== 'In progress' || !i.agent) return;
    if (!i.artifact) {
      i.artifact = i.title;
      i.type = i.key.startsWith('WEB-') ? 'App' : 'Report';
    }
    i.revisions.push(revision(i.agent, detail || i.description || i.title));
    i.state = 'In review';
    i.events.unshift(i.agent + ' submitted v' + i.revisions.length);
    this.data.feed = [i.key, ...this.data.feed.filter((k) => k !== i.key)];
    this.review(i.key);
  }

  async verdict(i: Issue, version: number, action: string, text: string): Promise<boolean> {
    if (this.stale || this.busy) return false;
    if (i.state !== 'In review' || version !== i.revisions.length - 1) return false;
    const rev = i.revisions[version];
    if (!rev) return false;
    const canJudge = rev.verdict === 'Pending' || rev.verdict === 'Feedback';
    const apiVerdict: ReviewVerdict =
      action === 'Accepted'
        ? 'accept'
        : action === 'Changes requested'
          ? 'request_changes'
          : action === 'Rejected'
            ? 'reject'
            : 'feedback';
    if (apiVerdict !== 'feedback' && !canJudge) return false;
    if (apiVerdict !== 'accept' && !text.trim()) return false;

    const result = await this.runMutation(async () => {
      await this.source.submitReview({
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: i.version,
        issueId: i.id,
        issueKey: i.key,
        revisionId: rev.id ?? `${i.key}-v${version + 1}`,
        revisionIndex: version,
        verdict: apiVerdict,
        feedback: text.trim(),
      });
      if (this.isHttp) {
        await this.refresh();
      }
      if (action === 'Changes requested') {
        this.toast(
          this.isHttp
            ? 'Feedback saved. Follow-up run started.'
            : 'Feedback saved. The next iteration is queued.',
        );
      } else if (action === 'Accepted') {
        this.toast('Revision accepted. The issue stays in review.');
      } else if (action === 'Rejected') {
        this.toast('Revision rejected.');
      } else {
        this.toast('Feedback recorded.');
      }
      return true;
    });
    return Boolean(result);
  }

  async complete(i: Issue): Promise<boolean> {
    if (this.stale || this.busy) return false;
    const result = await this.runMutation(async () => {
      await this.source.completeIssue({
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: i.version,
        issueId: i.id,
        issueKey: i.key,
      });
      if (this.isHttp) {
        await this.refresh();
        this.toast('Issue completed.');
      }
      return true;
    });
    return Boolean(result);
  }

  resolve(key: string, allow: boolean) {
    const d = this.pending.find((p) => p.key === key);
    if (!d || d.readOnly || this.stale) return;
    d.resolved = allow ? 'Approved' : 'Declined';
    if (key === 'skill') this.data.skills[0].status = allow ? 'Active' : 'Dismissed';
    else {
      const i = this.find(key);
      if (allow && i.state === 'Blocked') i.state = 'Todo';
      i.events.unshift(d.resolved + ' · ' + d.title + ' · iteration ' + d.iteration);
    }
    this.decision = '';
    this.toast(d.resolved + ' in this prototype');
  }

  newThread(title: string, id = crypto.randomUUID().toString()) {
    this.data.threads.unshift(thread(id, title));
    return this.data.threads[0];
  }

  send() {
    const t = this.chat,
      text = t.draft.trim();
    if (!text || t.archived || !this.data.online) return;
    if (text === '/new') {
      if (t.id !== this.data.primary) {
        this.toast('Return Home to reset the primary conversation.');
        return;
      }
      t.archived = true;
      t.draft = '';
      t.title = t.turns[0]?.text.slice(0, 40) || 'Earlier conversation';
      this.data.primary = this.newThread('Primary conversation').id;
      this.go('Home');
      return;
    }
    const list = this.data.issues.filter(
      (i) => !this.data.context || i.key.startsWith(this.data.context + '-'),
    );
    const reviews = list.filter((i) => i.state === 'In review');
    const blocked = list.filter((i) => i.state === 'Blocked');
    const reply = /block|stuck/i.test(text)
      ? blocked.map((i) => i.key + ' · ' + i.title).join('\n') || 'No blocked issues in this view.'
      : /pending|approval/i.test(text)
        ? this.pending.map((d) => d.title).join(' · ') || 'Your inbox is clear.'
        : reviews.length
          ? reviews.length +
            ' ready for review. Start with ' +
            reviews[0].artifact +
            ' by ' +
            reviews[0].agent +
            '. ' +
            blocked.length +
            ' blocked.'
          : 'No reviews waiting here. You can turn this message into an issue.';
    t.turns.push({ text, reply });
    t.draft = '';
    this.go('Conversation', t.id);
  }
}
