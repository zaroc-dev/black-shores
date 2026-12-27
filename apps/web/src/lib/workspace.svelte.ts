import {
  emptyWorkspaceData,
  revision,
  seed,
  thread,
  type AgentProfile,
  type Epic,
  type Issue,
  type PeerMessage,
  type PendingDecision,
  type PolicyEffect,
  type ProfileDefinition,
  type Project,
  type Stage,
  type Thread,
  type Turn,
  type ConversationApproval,
  type ApprovalChoice,
  type WorkspaceData,
  type WorkspaceEvent,
} from './fixtures';
import { apiMoveAction, boardMove } from './boardMoves';
import {
  ConflictError,
  DataSourceError,
  ValidationError,
  newIdempotencyKey,
  type ConversationsSnapshot,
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
  /** Stable ID of the epic an "Edit epic" drawer edits. */
  epicTarget = $state('');
  issueDraft = $state('');
  pendingAssignee = $state('');
  selected = $state(0);
  /** Whether the open issue panel was opened on a specific revision. */
  revisionFocus = $state(false);
  decision = $state('');
  conversation = $state('');
  notice = $state('');
  conflict = $state('');
  loadError = $state('');
  ready = $state('Standalone');
  stale = $state(false);
  loading = $state(false);
  /** Whether the API workspace has loaded at least once. */
  loaded = $state(false);
  busy = $state(false);
  events = $state<WorkspaceEvent[]>([]);
  eventsLoading = $state(false);
  eventsNextCursor = $state(0);
  eventsHasMore = $state(false);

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
  // Sequence numbers of the latest workspace read started and the latest one applied.
  private refreshStarted = 0;
  private refreshApplied = 0;
  // Owner intents whose outcome is unknown, by operation and target.
  // `fulfilled` reports whether authoritative server state shows the intent's effect.
  private pendingIntents = new Map<
    string,
    {
      input: string;
      command: { idempotencyKey: string };
      fulfilled?: (data: WorkspaceData) => boolean;
    }
  >();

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

  /** True while API data has not loaded, so empty lists must not read as "nothing here". */
  get unloaded(): boolean {
    return this.isHttp && (this.loading || Boolean(this.loadError));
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
    clearInterval(this.conversationTimer);
    clearInterval(this.agentTimer);
  }

  async init() {
    if (!this.isHttp) {
      this.ready = await this.source.checkReady();
      return;
    }
    this.loading = true;
    // Keep any startup error (and its Retry) visible until a refresh succeeds.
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

  /**
   * Reloads authoritative state. Reads overlap (background polling, mutations, retries), so each
   * is numbered when it starts and only applies if no later-started read has already applied:
   * an older snapshot never overwrites a newer one. A superseded read's failure is not reported,
   * because newer authoritative state is already shown.
   */
  async refresh(options: { selectLatestFor?: string } = {}) {
    if (!this.isHttp) return;
    const seq = ++this.refreshStarted;
    let next: WorkspaceData;
    try {
      next = await this.source.loadWorkspace();
    } catch (err) {
      if (seq < this.refreshApplied) return;
      throw err;
    }
    if (seq < this.refreshApplied) return;
    this.refreshApplied = seq;
    const prevShowWaves = this.data.showWaves;
    const prevContext = this.data.context;
    next.showWaves = prevShowWaves;
    next.context = next.projects.some((p) => p.key === prevContext) ? prevContext : '';

    // Preserve any known run progress until the next run poll resolves.
    const prevRunById = new Map(this.data.issues.map((i) => [i.id, i.run ?? null]));
    for (const item of next.issues) {
      if (item.activeRun && prevRunById.has(item.id)) {
        item.run = prevRunById.get(item.id) ?? null;
      }
    }

    // A refresh showing a pending priority already in effect settles that intent, so a later
    // choice of the same priority is new. Unconfirmed intents keep their original command.
    for (const [slot, pending] of this.pendingIntents) {
      if (!slot.startsWith('priority ')) continue;
      const cmd = pending.command as { issueId?: string; priority?: string };
      if (next.issues.some((i) => i.id === cmd.issueId && i.priority === cmd.priority)) {
        this.pendingIntents.delete(slot);
      }
    }
    // Planning intents settle the same way once a refresh shows their exact effect, so a later
    // identical request (after a restore, another tab's reversal, ...) is a new operation.
    // Intents not yet observed keep their original command, key and expected version.
    for (const [slot, pending] of this.pendingIntents) {
      if (pending.fulfilled?.(next)) this.pendingIntents.delete(slot);
    }

    this.keepDrafts(next.threads);
    this.data = next;
    this.loaded = true;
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
    this.syncConversationPolling();
    this.syncAgentsPolling();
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
        try {
          await this.refresh({ selectLatestFor: finishedKey });
        } catch {
          // Keep the current state; the run still reads as active, so the next tick retries.
        }
      }
    } finally {
      this.polling = false;
    }
  }

  async loadFileText(url: string): Promise<string> {
    return this.source.loadRevisionFileText(url);
  }

  /**
   * Runs one owner intent. A network or server failure may hide a committed write, so the
   * intent stays pending: resubmitting the same owner input resends the ORIGINAL command
   * (key, expected version and scope) and the API replays the original result. Background
   * refreshes never rebuild it, and stale targets still fail closed with a conflict.
   * Success, conflicts, rejections or changed owner input end the pending intent.
   * `cycle` names the target lifecycle stage the owner acted on; once a refresh shows the
   * target in a later stage, the same input is a new intent rather than a retry. Forms pass
   * their own identity here, so a newly opened form never resends an abandoned one's command.
   * `fulfilled` reports whether authoritative state shows the intent's effect; a background
   * refresh uses it to settle intents early. Separately, a resent command may be answered from
   * the server's receipt of an earlier commit that was since overwritten, reversed or deleted:
   * nothing new was written. `verify` checks a resent command's result against refreshed state
   * and names any divergence (it defaults to `fulfilled`); the owner is then told, the draft is
   * kept, and only a new, deliberate action writes again. Form-scoped intents omit `fulfilled`
   * so a refresh never retires them, but still verify their replays.
   */
  private async runMutation<
    C extends {
      expectedVersion: number;
      scopeId?: string;
      issueId?: string;
      epicId?: string;
      projectKey?: string;
    },
    T,
  >(
    op: string,
    command: C,
    fn: (cmd: C & { idempotencyKey: string }) => Promise<T>,
    cycle = '',
    fulfilled?: (data: WorkspaceData) => boolean,
    verify?: (data: WorkspaceData, result: T) => string,
  ): Promise<T | undefined> {
    if (this.busy || this.stale) return undefined;
    // One pending intent per operation and the resource whose version it consumes, so unrelated
    // writes never share one. Issue creation consumes its project's version, whatever epic it names.
    const slot = this.slot(
      op,
      op === 'create'
        ? (command.projectKey ?? '')
        : (command.issueId ?? command.epicId ?? command.projectKey ?? ''),
    );
    // Server metadata is not owner input; it is fixed by the original snapshot.
    const { expectedVersion: _version, scopeId: _scope, ...ownerInput } = command;
    const input = JSON.stringify([ownerInput, cycle]);
    let pending = this.pendingIntents.get(slot);
    const resent = pending?.input === input;
    if (!pending || !resent) {
      pending = {
        input,
        command: { ...command, idempotencyKey: newIdempotencyKey() },
        fulfilled,
      };
      this.pendingIntents.set(slot, pending);
    }
    const sent = pending.command as C & { idempotencyKey: string };
    const check = pending.fulfilled;
    this.busy = true;
    this.conflict = '';
    try {
      const result = await fn(sent);
      this.pendingIntents.delete(slot);
      // A version change alone proves nothing; only the intended effect does.
      const diverged = !resent
        ? ''
        : verify
          ? verify(this.data, result)
          : check && !check(this.data)
            ? 'This request was already applied earlier, but it has since been changed elsewhere. ' +
              'Nothing new was saved. Review the current state and repeat the action to apply it now.'
            : '';
      if (diverged) {
        this.conflict = diverged;
        this.toast(diverged);
        return undefined;
      }
      return result;
    } catch (err) {
      const mayHaveCommitted =
        err instanceof DataSourceError &&
        !(err instanceof ConflictError) &&
        !(err instanceof ValidationError);
      if (!mayHaveCommitted) this.pendingIntents.delete(slot);
      // A target deleted elsewhere: show current state rather than a raw code.
      const gone = err instanceof ValidationError && err.status === 404;
      if (err instanceof ConflictError || gone) {
        this.conflict = gone
          ? 'This no longer exists; it was removed elsewhere. Refreshed to the latest state.'
          : err.message;
        this.toast(this.conflict);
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

  private slot(op: string, resource: string): string {
    return op + ' ' + resource;
  }

  /**
   * True while an owner intent for this operation and resource has an unknown outcome, so its
   * form must keep resending the original command rather than rebase on refreshed state.
   */
  hasPendingIntent(op: string, resource: string): boolean {
    return this.pendingIntents.has(this.slot(op, resource));
  }

  /** Whether the project owning this project or issue key is archived. */
  archived(key: string): boolean {
    return Boolean(this.projectFor(key).archivedAt);
  }

  /** Projects that accept new work, in navigation order. */
  get activeProjects(): Project[] {
    return this.data.projects.filter((p) => !p.archivedAt);
  }

  route() {
    const [name, key, tab] = location.hash.slice(1).split('/');
    this.view = name?.replaceAll('-', ' ') || 'Home';
    if (this.view === 'Home') this.conversation = '';
    if (this.view === 'Project') {
      // An empty workspace has no such project either, once the API has answered.
      const known = !this.isHttp || this.loaded;
      if (known && !this.data.projects.some((p) => p.key === key)) {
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
    // Opening a specific revision (e.g. from the artifact feed) leads with its preview.
    this.revisionFocus = version !== undefined;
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
    epicId = '',
    criteria = '',
    form = '',
  ): Promise<Issue | undefined> {
    const projectObj = this.data.projects.find((p) => p.key === project);
    const parentObj = parent ? this.findOptional(parent) : undefined;
    const command = {
      expectedVersion: projectObj?.version ?? 1,
      projectKey: project,
      title,
      description,
      acceptanceCriteria: criteria,
      priority,
      parentId: parentObj?.id ?? null,
      parentKey: parent,
      // Subissues derive their root's epic, so only roots name one.
      epicId: parent || !epicId ? undefined : epicId,
      agent,
    };
    // The issue form's identity scopes the intent: retrying that form resends the original
    // command, while a newly opened form, even with the same fields, is a new request.
    return this.runMutation(
      'create',
      command,
      async (cmd) => {
        const created = await this.source.createIssue(cmd);
        if (this.isHttp) {
          this.pendingAssignee = agent;
          await this.refresh();
        }
        return this.findOptional(created.key) ?? created;
      },
      form,
    );
  }

  /**
   * Creates a durable project. The server owns key validation and uniqueness. An unresolved
   * create is never settled by observation, since seeing the key proves nothing about which
   * request made it. Retrying the issuing form (`form`) replays the original command; a new
   * form is a new request, which the server rejects if the key is taken.
   */
  async createProject(
    key: string,
    name: string,
    description: string,
    form = '',
  ): Promise<Project | undefined> {
    const command = { expectedVersion: 0 as const, key, name, description };
    const created = await this.runMutation(
      'project.create',
      command,
      async (cmd) => {
        const made = await this.source.createProject(cmd);
        if (this.isHttp) await this.refresh();
        return this.data.projects.find((p) => p.key === made.key) ?? made;
      },
      form,
    );
    if (created) this.toast(`Created ${created.name}.`);
    return created;
  }

  /**
   * Saves project details drafted against `expectedVersion`, the version the owner saw when the
   * draft began, never a version a later refresh happened to load.
   */
  async updateProject(
    p: Project,
    name: string,
    description: string,
    expectedVersion = p.version,
    form = '',
  ): Promise<boolean> {
    const command = { expectedVersion, projectKey: p.key, name, description };
    const result = await this.runMutation(
      'project.update',
      command,
      async (cmd) => {
        await this.source.updateProject(cmd);
        if (this.isHttp) await this.refresh();
        return true;
      },
      form,
      (data) =>
        data.projects.some((x) => x.key === p.key && x.name === name.trim() && x.about === description),
    );
    if (result) this.toast('Project saved.');
    return Boolean(result);
  }

  async updateProjectPolicy(
    p: Project,
    rules: Record<string, PolicyEffect>,
    expectedVersion = p.version,
    form = '',
  ): Promise<boolean> {
    if (!this.isHttp || !this.source.updateProjectPolicy) return false;
    const command = { expectedVersion, projectKey: p.key, rules };
    const result = await this.runMutation(
      'project.policy',
      command,
      async (cmd) => {
        await this.source.updateProjectPolicy!(cmd);
        await this.refresh();
        return true;
      },
      form,
    );
    if (result) this.toast('Project permissions updated.');
    return Boolean(result);
  }

  async archiveProject(p: Project): Promise<boolean> {
    const command = { expectedVersion: p.version, projectKey: p.key };
    const result = await this.runMutation(
      'project.archive',
      command,
      async (cmd) => {
        await this.source.archiveProject(cmd);
        if (this.isHttp) await this.refresh();
        return true;
      },
      String(p.archivedAt ?? ''),
      (data) => data.projects.some((x) => x.key === p.key && Boolean(x.archivedAt)),
    );
    if (result) this.toast(`${p.name} archived. Its issues and history are kept.`);
    return Boolean(result);
  }

  async restoreProject(p: Project): Promise<boolean> {
    const command = { expectedVersion: p.version, projectKey: p.key };
    const result = await this.runMutation(
      'project.restore',
      command,
      async (cmd) => {
        await this.source.restoreProject(cmd);
        if (this.isHttp) await this.refresh();
        return true;
      },
      String(p.archivedAt ?? ''),
      (data) => data.projects.some((x) => x.key === p.key && !x.archivedAt),
    );
    if (result) this.toast(`${p.name} restored.`);
    return Boolean(result);
  }

  /**
   * Creating an epic consumes the project's version. Epics have no client-chosen identity and
   * titles need not be unique, so an observed same-titled epic cannot prove which request
   * created it. The intent is therefore never settled by observation: it belongs to the form
   * that issued it (`form`), so retrying that form replays the original command, while a new
   * form, such as recreating a deleted epic, is a new intent.
   */
  async createEpic(projectKey: string, title: string, description = '', form = ''): Promise<boolean> {
    const p = this.data.projects.find((x) => x.key === projectKey);
    if (!p) return false;
    const command = { expectedVersion: p.version, projectKey, title, description };
    const result = await this.runMutation(
      'epic.create',
      command,
      async (cmd) => {
        const made = await this.source.createEpic(cmd);
        if (this.isHttp) await this.refresh();
        return made;
      },
      form,
      undefined,
      // A replay names the epic the original request created, by its stable ID; another epic
      // with the same title is not that epic.
      (data, made) => {
        const now = this.epicById(data, made.id);
        if (!now) {
          return (
            'This form’s epic was already created earlier, but it has since been deleted elsewhere. ' +
            'Nothing new was created. Create it again to add a new epic.'
          );
        }
        return now.title === title.trim() && now.description === description
          ? ''
          : 'This form’s epic was already created earlier, but it has since been changed elsewhere ' +
              `(now titled “${now.title}”). Nothing new was created. ` +
              'Close to keep it, or create again to add a new epic.';
      },
    );
    return Boolean(result);
  }

  private epicById(data: WorkspaceData, id: string): Epic | undefined {
    for (const p of data.projects) {
      const found = p.epics.find((e) => e.id === id);
      if (found) return found;
    }
    return undefined;
  }

  /**
   * Renames an epic at the version the owner saw. Like epic creation, the intent belongs to the
   * form (`form`) that issued it: retrying that form replays the original command even after a
   * refresh shows its effect, and a later form is a new intent.
   */
  async updateEpic(epic: Epic, title: string, description: string, form = ''): Promise<boolean> {
    const command = { expectedVersion: epic.version, epicId: epic.id, title, description };
    const result = await this.runMutation(
      'epic.update',
      command,
      async (cmd) => {
        await this.source.updateEpic(cmd);
        if (this.isHttp) await this.refresh();
        return true;
      },
      form,
      undefined,
      (data) => {
        const now = this.epicById(data, epic.id);
        if (!now) return 'This epic no longer exists.';
        return now.title === title.trim() && now.description === description
          ? ''
          : 'This save was already applied earlier, but the epic has since been changed elsewhere. ' +
              'Nothing new was saved.';
      },
    );
    return Boolean(result);
  }

  /** Deletes an empty epic; the server refuses while any root issue belongs to it. */
  async deleteEpic(epic: Epic): Promise<boolean> {
    const command = { expectedVersion: epic.version, epicId: epic.id };
    const result = await this.runMutation(
      'epic.delete',
      command,
      async (cmd) => {
        await this.source.deleteEpic(cmd);
        if (this.isHttp) await this.refresh();
        return true;
      },
      '',
      (data) => !data.projects.some((p) => p.epics.some((e) => e.id === epic.id)),
    );
    if (result) this.toast(`Deleted epic ${epic.title}.`);
    return Boolean(result);
  }

  /** Root membership only. Subissues follow their root's epic. */
  async setIssueEpic(i: Issue, epicId: string | null): Promise<boolean> {
    if (i.parent || (i.epicId ?? null) === epicId) return false;
    const command = {
      expectedVersion: i.version,
      issueId: i.id,
      issueKey: i.key,
      targetEpicId: epicId,
    };
    const result = await this.runMutation(
      'issue.epic',
      command,
      async (cmd) => {
        await this.source.setIssueEpic(cmd);
        if (this.isHttp) await this.refresh();
        return true;
      },
      String(i.epicId ?? ''),
      (data) => data.issues.some((x) => x.id === i.id && (x.epicId ?? null) === epicId),
    );
    return Boolean(result);
  }

  /** Explicit prerequisites as loaded, by stable ID; unknown IDs are kept so they stay visible. */
  prerequisites(i: Issue): { id: string; issue: Issue | undefined }[] {
    return (i.dependencyIds ?? []).map((id) => ({
      id,
      issue: this.data.issues.find((x) => x.id === id),
    }));
  }

  /** Prerequisites not yet Done (missing ones count as not done). */
  openPrerequisites(i: Issue): { id: string; issue: Issue | undefined }[] {
    return this.prerequisites(i).filter((p) => p.issue?.state !== 'Done');
  }

  /** Issues that list this one as a prerequisite. */
  requiredBy(i: Issue): Issue[] {
    return this.data.issues.filter((x) => x.dependencyIds?.includes(i.id));
  }

  /**
   * Saves a scope draft written against `base` (the version and scope the owner saw when the
   * draft began, never ones a later refresh loaded). The intent belongs to the editor (`form`):
   * resubmitting the same draft from it after an unknown outcome resends the original command,
   * key and pins, and the server replays its receipt. A changed draft is a new intent.
   */
  async updateIssueScope(
    i: Issue,
    draft: { title: string; description: string; criteria: string },
    base: { version: number; scopeId: string },
    form: string,
  ): Promise<Issue | undefined> {
    const command = {
      expectedVersion: base.version,
      scopeId: base.scopeId,
      issueId: i.id,
      issueKey: i.key,
      title: draft.title,
      description: draft.description,
      acceptanceCriteria: draft.criteria,
    };
    const result = await this.runMutation(
      'issue.update',
      command,
      async (cmd) => this.issueResult(await this.source.updateIssueScope(cmd)),
      form,
      undefined,
      (data, saved) => this.replayDivergence(data, saved, 'This scope edit'),
    );
    // The issue exactly as this command's (possibly replayed) receipt describes it.
    return result;
  }

  /**
   * Captures the issue exactly as a command's response describes it, then refreshes. For a
   * replayed command this is the original receipt, which may predate later changes.
   */
  private async issueResult(returned: Issue): Promise<Issue> {
    const saved = {
      ...returned,
      dependencyIds: [...(returned.dependencyIds ?? [])],
    };
    if (this.isHttp) await this.refresh();
    return saved;
  }

  /**
   * A replayed receipt proves only that the original command committed. If the refreshed issue
   * no longer matches the issue that command produced (version, scope, state or prerequisites),
   * something changed it since, even when the text or prerequisites read the same again.
   */
  private replayDivergence(data: WorkspaceData, saved: Issue, what: string): string {
    const now = data.issues.find((x) => x.id === saved.id);
    if (!now) {
      return `${what} was already saved earlier, but the issue no longer exists. Nothing new was saved.`;
    }
    const same =
      now.version === saved.version &&
      (now.scopeId ?? '') === (saved.scopeId ?? '') &&
      now.state === saved.state &&
      JSON.stringify([...(now.dependencyIds ?? [])].sort()) ===
        JSON.stringify([...(saved.dependencyIds ?? [])].sort());
    if (same) return '';
    const scopeMoved = (now.scopeId ?? '') !== (saved.scopeId ?? '');
    return (
      `${what} was already saved earlier (v${saved.version}, ${saved.state}), but the issue has ` +
      `since changed elsewhere (now v${now.version}, ${now.state}` +
      (scopeMoved ? ', under a newer scope' : '') +
      // The editor knows whether the current state already matches the draft, so it alone says
      // whether a new save is possible; this notice never promises one.
      '). Nothing new was saved. Your draft is kept; review the current state and the note beside your draft.'
    );
  }

  /**
   * Replaces the explicit prerequisites with `requiresIssueIds` (stable IDs, sorted so one
   * selection is one intent). Same pinning and retry rules as `updateIssueScope`.
   */
  async setIssueDependencies(
    i: Issue,
    requiresIssueIds: string[],
    base: { version: number; scopeId: string },
    form: string,
  ): Promise<Issue | undefined> {
    const ids = [...requiresIssueIds].sort();
    const command = {
      expectedVersion: base.version,
      scopeId: base.scopeId,
      issueId: i.id,
      issueKey: i.key,
      requiresIssueIds: ids,
    };
    const result = await this.runMutation(
      'issue.dependencies',
      command,
      async (cmd) => this.issueResult(await this.source.setDependencies(cmd)),
      form,
      undefined,
      (data, saved) => this.replayDivergence(data, saved, 'This prerequisite change'),
    );
    return result;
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
    const command = { expectedVersion: i.version, issueId: i.id, issueKey: i.key, priority };
    const result = await this.runMutation('priority', command, async (cmd) => {
      await this.source.setPriority(cmd);
      if (this.isHttp) await this.refresh();
      return true;
    });
    return Boolean(result);
  }

  async assign(i: Issue, profileId: string, profileName?: string): Promise<boolean> {
    const profile = this.data.agents.find((a) => a.id === profileId || a.name === profileId);
    const resolvedId = profile?.id ?? profileId;
    const resolvedName = profileName ?? profile?.name ?? profileId;
    const command = {
      expectedVersion: i.version,
      issueId: i.id,
      issueKey: i.key,
      profileId: resolvedId,
      profileName: resolvedName,
      scopeId: i.scopeId,
    };
    const result = await this.runMutation(
      'assign',
      command,
      async (cmd) => {
        await this.source.assignIssue(cmd);
        this.pendingAssignee = '';
        if (this.isHttp) {
          await this.refresh();
          this.toast(
            resolvedId === 'fake'
              ? `Assigned ${resolvedName}. Fixture run started.`
              : `Assigned ${resolvedName}. Queued for a worker.`,
          );
        }
        return true;
      },
      this.issueCycle(i),
    );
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
      const command = {
        expectedVersion: i.version,
        issueId: i.id,
        issueKey: i.key,
        status: target,
        nextSiblingId: beforeIssue?.id ?? null,
        beforeKey: before,
        action,
        scopeId: i.scopeId,
        reason,
      };
      const result = await this.runMutation('move', command, async (cmd) => {
        await this.source.moveIssue(cmd);
        await this.refresh();
        return true;
      });
      return Boolean(result);
    }

    const command = {
      expectedVersion: i.version,
      issueId: i.id,
      issueKey: i.key,
      status: target,
      nextSiblingId: before ?? null,
      beforeKey: before,
      action: apiMoveAction(i.state, target) ?? 'reorder',
      scopeId: i.scopeId,
      reason,
    };
    const result = await this.runMutation('move', command, async (cmd) => {
      await this.source.moveIssue(cmd);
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

    const command = {
      expectedVersion: i.version,
      issueId: i.id,
      issueKey: i.key,
      revisionId: rev.id ?? `${i.key}-v${version + 1}`,
      revisionIndex: version,
      verdict: apiVerdict,
      feedback: text.trim(),
    };
    const result = await this.runMutation('review', command, async (cmd) => {
      await this.source.submitReview(cmd);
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

  /** Load the latest run of one issue, including why a queued run is waiting. */
  async loadRun(i: Issue): Promise<void> {
    if (!this.isHttp) return;
    try {
      i.run = await this.source.loadIssueRun(i.id);
    } catch {
      // The panel keeps its last known run; the next refresh retries.
    }
  }

  async controlRun(i: Issue, action: 'stop' | 'retry' | 'reconcile'): Promise<boolean> {
    const control = this.source.controlRun;
    if (!control || !i.run || this.stale || this.busy) return false;
    const command = { expectedVersion: i.version, issueId: i.id, issueKey: i.key, runId: i.run.id };
    const done = {
      stop: 'Run stopped.',
      retry: 'Run queued for another attempt.',
      reconcile: 'Retained output submitted for review.',
    }[action];
    const result = await this.runMutation(
      `run.${action}`,
      command,
      async (cmd) => {
        await control.call(this.source, { ...cmd, action });
        await this.refresh();
        const latest = this.findOptional(i.key);
        if (latest) await this.loadRun(latest);
        this.toast(done);
        return true;
      },
      `${i.run.id}:${i.run.state}`,
    );
    return Boolean(result);
  }

  async complete(i: Issue): Promise<boolean> {
    if (this.stale || this.busy) return false;
    const command = { expectedVersion: i.version, issueId: i.id, issueKey: i.key };
    const result = await this.runMutation(
      'complete',
      command,
      async (cmd) => {
        await this.source.completeIssue(cmd);
        if (this.isHttp) {
          await this.refresh();
          this.toast('Issue completed.');
        }
        return true;
      },
      this.issueCycle(i),
    );
    return Boolean(result);
  }

  /**
   * The issue lifecycle stage an assignment or completion acts on. A lost write that a refresh
   * later shows as run, reviewed, completed or reopened must not absorb the owner's next one;
   * an unresolved write leaves this unchanged, so its retry still resends the original command.
   */
  private issueCycle(i: Issue): string {
    return `${i.state}:${i.revisions.length}`;
  }

  resolve(key: string, allow: boolean) {
    if (this.isHttp && this.source.resolveDecision) {
      void this.resolveHttp(key, allow);
      return;
    }
    const d = this.pending.find((p) => (p.id ?? p.key) === key || p.key === key);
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

  private async resolveHttp(idOrKey: string, allow: boolean): Promise<boolean> {
    if (!this.source.resolveDecision || this.stale) return false;
    const d = this.data.pending.find((p) => (p.id ?? p.key) === idOrKey || p.key === idOrKey);
    if (!d || !d.id || d.readOnly) return false;
    const choice: 'approve' | 'decline' = allow ? 'approve' : 'decline';
    const command = {
      expectedVersion: d.version ?? 1,
      decisionId: d.id,
      choice,
      targetDigest: d.targetDigest ?? '',
      surface: 'web' as const,
    };
    const result = await this.runMutation(
      'decision.resolve',
      command,
      async (cmd) => {
        await this.source.resolveDecision!(cmd);
        await this.refresh();
        return true;
      },
      `${d.id}:${d.version ?? 1}:${choice}`,
    );
    if (result) {
      this.toast(allow ? 'Decision approved.' : 'Decision declined.');
    }
    return Boolean(result);
  }

  async revokeDecision(d: PendingDecision, reason = ''): Promise<boolean> {
    if (!this.isHttp || !this.source.revokeDecision || !d.id || d.readOnly || this.stale) {
      return false;
    }
    const command = {
      expectedVersion: d.version ?? 1,
      decisionId: d.id,
      reason,
    };
    const result = await this.runMutation(
      'decision.revoke',
      command,
      async (cmd) => {
        await this.source.revokeDecision!(cmd);
        await this.refresh();
        return true;
      },
      `${d.id}:${d.version ?? 1}:revoke`,
    );
    if (result) {
      this.toast('Decision revoked.');
    }
    return Boolean(result);
  }

  async loadEvents(projectKey?: string) {
    if (!this.isHttp || !this.source.loadEvents) return;
    this.eventsLoading = true;
    try {
      const page = await this.source.loadEvents({
        cursor: 0,
        limit: 200,
        ...(projectKey ? { projectKey } : {}),
      });
      this.events = [...page.events].reverse();
      this.eventsNextCursor = page.nextCursor;
      this.eventsHasMore = page.hasMore;
    } catch (err) {
      this.toast(err instanceof Error ? err.message : 'Unable to load event history.');
    } finally {
      this.eventsLoading = false;
    }
  }

  async loadIssueMessages(issueId: string): Promise<PeerMessage[]> {
    if (!this.isHttp || !this.source.loadIssueMessages) return [];
    return this.source.loadIssueMessages(issueId);
  }

  async sendIssueMessage(
    issueId: string,
    recipientActorId: string,
    body: string,
  ): Promise<PeerMessage | null> {
    if (!this.isHttp || !this.source.sendIssueMessage) return null;
    return this.source.sendIssueMessage({
      idempotencyKey: newIdempotencyKey(),
      issueId,
      recipientActorId,
      body,
    });
  }

  newThread(title: string, id = crypto.randomUUID().toString()) {
    this.data.threads.unshift(thread(id, title));
    return this.data.threads[0];
  }

  send() {
    if (this.isHttp) {
      void this.sendHttp();
      return;
    }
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

  // ── Persistent conversations (API) ─────────────────────────────────────────────

  /** Owner name from the session; the browser demo uses its sample owner. */
  ownerName = $state('');
  sending = $state(false);
  private conversationTimer: ReturnType<typeof setInterval> | undefined;
  private conversationPolling = false;
  /** Unconfirmed conversation commands by slot, so a retry after a lost response replays. */
  private conversationIntents = new Map<string, { body: string; key: string }>();

  private intentKey(slot: string, body: string) {
    const prev = this.conversationIntents.get(slot);
    const key = prev && prev.body === body ? prev.key : newIdempotencyKey();
    this.conversationIntents.set(slot, { body, key });
    return key;
  }

  /** Whether a failure leaves the outcome unknown, so the same command must be retried. */
  private outcomeUnknown(err: unknown) {
    return (
      err instanceof DataSourceError &&
      !(err instanceof ConflictError) &&
      !(err instanceof ValidationError) &&
      err.status !== 401
    );
  }

  private keepDrafts(threads: Thread[]) {
    const drafts = new Map(this.data.threads.map((t) => [t.id, t.draft]));
    for (const t of threads) t.draft = drafts.get(t.id) ?? t.draft;
  }

  private putThread(thread: Thread, draft?: string) {
    const index = this.data.threads.findIndex((t) => t.id === thread.id);
    thread.draft = draft ?? (index >= 0 ? this.data.threads[index].draft : '');
    if (index >= 0) this.data.threads[index] = thread;
    else this.data.threads.unshift(thread);
  }

  private applyConversations(snapshot: ConversationsSnapshot) {
    this.keepDrafts(snapshot.threads);
    this.data.threads = snapshot.threads;
    this.data.primary = snapshot.primaryId;
    this.data.online = snapshot.online;
    this.data.coordinatorName = snapshot.coordinatorName;
    this.data.coordinatorConfigured = snapshot.configured;
    this.data.coordinatorLive = snapshot.live;
  }

  async reloadConversations() {
    if (!this.isHttp) return;
    this.applyConversations(await this.source.loadConversations());
    this.syncConversationPolling();
  }

  /** Poll while any message waits for delivery or a reply; stop once all have settled. */
  private syncConversationPolling() {
    if (!this.isHttp || this.destroyed) return;
    const waiting = this.data.threads.some((t) =>
      t.turns.some((turn) => turn.state === 'queued' || turn.state === 'delivering'),
    );
    if (waiting && !this.conversationTimer) {
      this.conversationTimer = setInterval(async () => {
        if (this.conversationPolling) return;
        this.conversationPolling = true;
        try {
          await this.reloadConversations();
        } catch {
          // Transient; the next tick retries.
        } finally {
          this.conversationPolling = false;
        }
      }, 1500);
    } else if (!waiting && this.conversationTimer) {
      clearInterval(this.conversationTimer);
      this.conversationTimer = undefined;
    }
  }

  private conversationError(err: unknown) {
    const message = err instanceof Error ? err.message : 'The message could not be sent.';
    this.toast(
      this.outcomeUnknown(err) ? message + ' Send again to retry; it will not be duplicated.' : message,
    );
  }

  private async sendHttp() {
    const t = this.chat,
      text = t.draft.trim();
    if (!text || t.archived || this.sending || !this.source.sendMessage) return;
    if (text === '/new') return this.resetPrimary();
    if (!this.data.coordinatorConfigured) {
      this.toast(
        `${this.data.coordinatorName || 'The coordinator'} is not connected. Your draft is kept.`,
      );
      return;
    }
    const slot = 'send ' + t.id;
    const key = this.intentKey(slot, text);
    this.sending = true;
    try {
      const res = await this.source.sendMessage({ threadId: t.id, text, idempotencyKey: key });
      this.conversationIntents.delete(slot);
      this.putThread(res.thread, '');
      this.go('Conversation', t.id);
      this.syncConversationPolling();
    } catch (err) {
      if (!this.outcomeUnknown(err)) this.conversationIntents.delete(slot);
      this.conversationError(err);
      if (err instanceof ConflictError) await this.reloadConversations().catch(() => {});
    } finally {
      this.sending = false;
    }
  }

  /** `/new` from Home: archive the primary conversation and start a fresh one. */
  private async resetPrimary() {
    const t = this.chat;
    if (t.id !== this.data.primary) {
      this.toast('Return Home to reset the primary conversation.');
      return;
    }
    if (!this.source.newPrimary) return;
    const slot = 'new ' + t.id;
    const key = this.intentKey(slot, t.id);
    this.sending = true;
    try {
      await this.source.newPrimary({ expectedPrimaryId: t.id, idempotencyKey: key });
      this.conversationIntents.delete(slot);
      t.draft = '';
      await this.reloadConversations();
      this.conversation = '';
      this.go('Home');
    } catch (err) {
      if (!this.outcomeUnknown(err)) this.conversationIntents.delete(slot);
      this.conversationError(err);
      if (err instanceof ConflictError) await this.reloadConversations().catch(() => {});
    } finally {
      this.sending = false;
    }
  }

  /** Continue a turn in a dedicated thread that starts with the history up to it. */
  async continueInThread(turn: Turn) {
    const title = (turn.text || turn.reply).trim().slice(0, 40) || 'Follow-up';
    if (!this.isHttp || !this.source.branchThread) {
      const t = this.newThread(title);
      t.turns.push({ ...turn });
      this.go('Conversation', t.id);
      return;
    }
    const source = this.chat;
    const slot = 'branch ' + source.id + ' ' + (turn.id ?? '');
    const key = this.intentKey(slot, title);
    try {
      const thread = await this.source.branchThread({
        sourceThreadId: source.id,
        sourceMessageId: turn.id,
        title,
        idempotencyKey: key,
      });
      this.conversationIntents.delete(slot);
      this.putThread(thread, '');
      this.go('Conversation', thread.id);
    } catch (err) {
      if (!this.outcomeUnknown(err)) this.conversationIntents.delete(slot);
      this.conversationError(err);
    }
  }

  async retryMessage(turn: Turn) {
    if (!turn.id || !this.source.retryMessage) return;
    const slot = 'retry ' + turn.id;
    const key = this.intentKey(slot, turn.id);
    try {
      const thread = await this.source.retryMessage({ messageId: turn.id, idempotencyKey: key });
      this.conversationIntents.delete(slot);
      this.putThread(thread);
      this.syncConversationPolling();
    } catch (err) {
      if (!this.outcomeUnknown(err)) this.conversationIntents.delete(slot);
      this.conversationError(err);
      if (err instanceof ConflictError) await this.reloadConversations().catch(() => {});
    }
  }

  /** Answer one coordinator approval prompt; the server relays it to the exact run. */
  async decideApproval(approval: ConversationApproval, choice: ApprovalChoice) {
    if (!this.source.decideApproval) return;
    const slot = 'approve ' + approval.id;
    const key = this.intentKey(slot, choice);
    try {
      const thread = await this.source.decideApproval({
        approvalId: approval.id,
        choice,
        idempotencyKey: key,
      });
      this.conversationIntents.delete(slot);
      this.putThread(thread);
      this.syncConversationPolling();
    } catch (err) {
      if (!this.outcomeUnknown(err)) this.conversationIntents.delete(slot);
      this.conversationError(err);
      if (err instanceof ConflictError) await this.reloadConversations().catch(() => {});
    }
  }

  /** Autonomous threads answer approval prompts “once” automatically. */
  async setAutonomy(autoApprove: boolean) {
    const t = this.chat;
    if (t.archived) return;
    if (!this.isHttp || !this.source.setAutonomy) {
      t.autoApprove = autoApprove;
      return;
    }
    const slot = 'autonomy ' + t.id;
    const key = this.intentKey(slot, String(autoApprove));
    try {
      const thread = await this.source.setAutonomy({
        threadId: t.id,
        autoApprove,
        idempotencyKey: key,
      });
      this.conversationIntents.delete(slot);
      this.putThread(thread);
      this.syncConversationPolling();
    } catch (err) {
      if (!this.outcomeUnknown(err)) this.conversationIntents.delete(slot);
      this.conversationError(err);
      if (err instanceof ConflictError) await this.reloadConversations().catch(() => {});
    }
  }

  // ── PC-04: Profile definitions and agent identities ───────────────────────────

  private agentTimer: ReturnType<typeof setInterval> | undefined;
  private agentPolling = false;

  private syncAgentsPolling() {
    const hasPending = (this.data.agentRequests ?? []).some((r) => r.state === 'pending');
    if (this.isHttp && hasPending && !this.destroyed) {
      if (!this.agentTimer) {
        this.agentTimer = setInterval(() => void this.pollAgents(), 1000);
      }
    } else if (this.agentTimer) {
      clearInterval(this.agentTimer);
      this.agentTimer = undefined;
    }
  }

  private async pollAgents() {
    if (this.agentPolling || this.destroyed || !this.source.loadAgents) return;
    this.agentPolling = true;
    try {
      const snap = await this.source.loadAgents();
      if (this.destroyed) return;
      this.data.profileDefinitions = snap.definitions;
      this.data.agentRequests = snap.requests;
      this.data.agents = snap.agents;
      this.syncAgentsPolling();
    } catch {
      // Transient polling failure; retry on next tick.
    } finally {
      this.agentPolling = false;
    }
  }

  async reloadAgents() {
    if (!this.source.loadAgents) return;
    const snap = await this.source.loadAgents();
    this.data.profileDefinitions = snap.definitions;
    this.data.agentRequests = snap.requests;
    this.data.agents = snap.agents;
    this.syncAgentsPolling();
  }

  async createProfileDefinition(input: {
    name: string;
    origin?: 'managed' | 'declarative';
    role: string;
    instructions: string;
    runtime: string;
    model: string;
    environment: string;
    skillRefs: string[];
    toolRequests: string[];
  }): Promise<ProfileDefinition | null> {
    if (!this.source.createProfileDefinition) return null;
    this.busy = true;
    this.conflict = '';
    try {
      const def = await this.source.createProfileDefinition({
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: 0,
        ...input,
      });
      await this.reloadAgents();
      this.toast(`Saved profile definition “${def.name}”`);
      return def;
    } catch (err) {
      this.conflict = err instanceof Error ? err.message : 'Unable to save profile definition.';
      if (err instanceof ConflictError) await this.reloadAgents().catch(() => {});
      return null;
    } finally {
      this.busy = false;
    }
  }

  async updateProfileDefinition(
    def: ProfileDefinition,
    input: {
      name: string;
      role: string;
      instructions: string;
      runtime: string;
      model: string;
      environment: string;
      skillRefs: string[];
      toolRequests: string[];
    },
  ): Promise<ProfileDefinition | null> {
    if (!this.source.updateProfileDefinition) return null;
    this.busy = true;
    this.conflict = '';
    try {
      const updated = await this.source.updateProfileDefinition({
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: def.version,
        definitionId: def.id,
        ...input,
      });
      await this.reloadAgents();
      this.toast(`Updated profile definition “${updated.name}” (v${updated.version})`);
      return updated;
    } catch (err) {
      this.conflict = err instanceof Error ? err.message : 'Unable to update profile definition.';
      if (err instanceof ConflictError) await this.reloadAgents().catch(() => {});
      return null;
    } finally {
      this.busy = false;
    }
  }

  async requestAgentFromDefinition(
    def: ProfileDefinition,
    name?: string,
    temporaryIssueId?: string | null,
  ) {
    if (!this.source.requestAgent) return null;
    this.busy = true;
    this.conflict = '';
    try {
      const req = await this.source.requestAgent({
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: def.version,
        definitionId: def.id,
        name: name?.trim() || undefined,
        temporaryIssueId: temporaryIssueId || null,
      });
      await this.reloadAgents();
      this.toast(
        this.data.online
          ? `Requested coordinator to create “${req.requestedName}”`
          : `Queued “${req.requestedName}” until the coordinator is online`,
      );
      return req;
    } catch (err) {
      this.conflict = err instanceof Error ? err.message : 'Unable to request agent creation.';
      if (err instanceof ConflictError) await this.reloadAgents().catch(() => {});
      return null;
    } finally {
      this.busy = false;
    }
  }

  async updateAgentProfile(
    agent: AgentProfile,
    input: {
      name?: string;
      role: string;
      instructions: string;
      runtime: string;
      model: string;
      environment: string;
      skillRefs: string[];
      toolRequests: string[];
    },
  ): Promise<AgentProfile | null> {
    if (!this.source.updateAgentProfile || !agent.id) return null;
    this.busy = true;
    this.conflict = '';
    try {
      const updated = await this.source.updateAgentProfile({
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: agent.version ?? 1,
        profileId: agent.id,
        ...input,
      });
      await this.reloadAgents();
      this.toast(`Saved ${updated.name} v${updated.version ?? '?'}`);
      return updated;
    } catch (err) {
      this.conflict = err instanceof Error ? err.message : 'Unable to update agent profile.';
      if (err instanceof ConflictError) await this.reloadAgents().catch(() => {});
      return null;
    } finally {
      this.busy = false;
    }
  }

  async promoteAgentProfile(agent: AgentProfile, name?: string): Promise<AgentProfile | null> {
    if (!this.source.promoteAgentProfile || !agent.id) return null;
    this.busy = true;
    this.conflict = '';
    try {
      const promoted = await this.source.promoteAgentProfile({
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: agent.version ?? 1,
        profileId: agent.id,
        name: name?.trim() || undefined,
        saveDefinition: true,
      });
      await this.reloadAgents();
      this.toast(`Promoted “${promoted.name}” to a named profile`);
      return promoted;
    } catch (err) {
      this.conflict = err instanceof Error ? err.message : 'Unable to promote agent profile.';
      if (err instanceof ConflictError) await this.reloadAgents().catch(() => {});
      return null;
    } finally {
      this.busy = false;
    }
  }

  async toggleAgentProfile(agent: AgentProfile, disable: boolean): Promise<AgentProfile | null> {
    if (!this.source.toggleAgentProfile || !agent.id) return null;
    this.busy = true;
    this.conflict = '';
    try {
      const updated = await this.source.toggleAgentProfile({
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: agent.version ?? 1,
        profileId: agent.id,
        disable,
      });
      await this.reloadAgents();
      this.toast(disable ? `Disabled “${updated.name}”` : `Enabled “${updated.name}”`);
      return updated;
    } catch (err) {
      this.conflict = err instanceof Error ? err.message : 'Unable to change agent status.';
      if (err instanceof ConflictError) await this.reloadAgents().catch(() => {});
      return null;
    } finally {
      this.busy = false;
    }
  }

  async exportAgentProfile(agent: AgentProfile): Promise<string | null> {
    if (!this.source.exportAgentProfile || !agent.id) return null;
    try {
      const doc = await this.source.exportAgentProfile(agent.id);
      return JSON.stringify(doc, null, 2);
    } catch (err) {
      this.conflict = err instanceof Error ? err.message : 'Unable to export agent profile.';
      return null;
    }
  }
}
