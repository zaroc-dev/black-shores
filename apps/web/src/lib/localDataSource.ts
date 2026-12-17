import {
  ConflictError,
  ValidationError,
  dependencyBlockedMessage,
  dependencyCycleMessage,
  newIdempotencyKey,
  type ArtifactRecord,
  type AssignIssueCommand,
  type BoardSnapshot,
  type CompleteIssueCommand,
  type ConversationsSnapshot,
  type CreateEpicCommand,
  type CreateIssueCommand,
  type CreateProjectCommand,
  type DataSource,
  type DeleteEpicCommand,
  type MoveIssueCommand,
  type ProjectLifecycleCommand,
  type SetDependenciesCommand,
  type SetIssueEpicCommand,
  type SetPriorityCommand,
  type SubmitReviewCommand,
  type UpdateEpicCommand,
  type UpdateIssueScopeCommand,
  type UpdateProjectCommand,
} from './dataSource';
import {
  issue,
  seed,
  type Epic,
  type Issue,
  type Project,
  type PendingDecision,
  type RunProgress,
  type WorkspaceData,
} from './fixtures';
import { boardMove } from './boardMoves';

// Version 3 stores epics as stable-ID records instead of title strings.
export const storageKey = 'black-shores.demo.3';

export class LocalDataSource implements DataSource {
  readonly kind = 'local' as const;
  private state: WorkspaceData;
  private receipts = new Map<string, Issue>();
  private planningReceipts = new Map<string, unknown>();

  /** Replays a simulated planning command by key, mirroring server receipts. */
  private once<T>(op: string, key: string, apply: () => T): T {
    const slot = op + ':' + key;
    if (this.planningReceipts.has(slot)) return this.planningReceipts.get(slot) as T;
    const result = apply();
    this.planningReceipts.set(slot, result);
    return result;
  }

  private project(key: string): Project {
    const project = this.state.projects.find((p) => p.key === key);
    if (!project) throw new ValidationError('Project not found', 404, 'not_found');
    return project;
  }

  /**
   * Mirrors the server: an archived project rejects planning and anything that starts work, while
   * feedback, accept, reject and completion on retained evidence still apply. Receipts for commands
   * that already applied replay before this check.
   */
  private requireActive(projectKey: string) {
    if (this.state.projects.find((p) => p.key === projectKey)?.archivedAt) {
      throw new ConflictError(
        'archived_project',
        'This project is archived. Restore it to plan or start work.',
      );
    }
  }

  private checkVersion(actual: number, expected: number) {
    if (actual !== expected) {
      throw new ConflictError('stale_version', 'This record changed elsewhere.', {
        currentVersion: actual,
      });
    }
  }

  private epicOwner(epicId: string): { project: Project; epic: Epic } {
    for (const project of this.state.projects) {
      const epic = project.epics.find((e) => e.id === epicId);
      if (epic) return { project, epic };
    }
    throw new ValidationError('Epic not found', 404, 'not_found');
  }

  /** Recomputes the displayed epic of a project's issues from root membership. */
  private relinkEpics(project: Project) {
    const issues = this.state.issues.filter((i) => i.projectKey === project.key);
    for (const item of issues) {
      const root = item.parent ? issues.find((r) => r.key === item.parent) : item;
      const epic = project.epics.find((e) => e.id === root?.epicId);
      item.epicId = epic?.id ?? null;
      item.epic = epic?.title ?? '';
    }
  }

  async createProject(cmd: CreateProjectCommand): Promise<Project> {
    return this.once('project.create', cmd.idempotencyKey, () => {
      if (!/^[A-Z][A-Z0-9]{0,9}$/.test(cmd.key) || !cmd.name.trim()) {
        throw new ValidationError('Use a key of 1–10 capital letters or digits and a name.');
      }
      if (this.state.projects.some((p) => p.key === cmd.key)) {
        throw new ConflictError('duplicate_project_key', 'Another project already uses that key.');
      }
      const project: Project = {
        id: newIdempotencyKey(),
        key: cmd.key,
        name: cmd.name.trim(),
        about: cmd.description,
        epics: [],
        archivedAt: null,
        intake: false,
        mentions: false,
        delivery: 'Manual review',
        pinned: true,
        version: 1,
      };
      this.state.projects.push(project);
      return this.project(cmd.key);
    });
  }

  async updateProject(cmd: UpdateProjectCommand): Promise<Project> {
    return this.once('project.update', cmd.idempotencyKey, () => {
      const project = this.project(cmd.projectKey);
      this.checkVersion(project.version, cmd.expectedVersion);
      if (project.archivedAt) throw new ConflictError('archived_project', 'Project is archived.');
      if (!cmd.name.trim()) throw new ValidationError('Name is required.');
      project.name = cmd.name.trim();
      project.about = cmd.description;
      project.version += 1;
      return project;
    });
  }

  async archiveProject(cmd: ProjectLifecycleCommand): Promise<Project> {
    return this.once('project.archive', cmd.idempotencyKey, () => {
      const project = this.project(cmd.projectKey);
      this.checkVersion(project.version, cmd.expectedVersion);
      if (project.archivedAt) throw new ConflictError('archived_project', 'Project is archived.');
      project.archivedAt = new Date().toISOString();
      project.pinned = false;
      project.version += 1;
      return project;
    });
  }

  async restoreProject(cmd: ProjectLifecycleCommand): Promise<Project> {
    return this.once('project.restore', cmd.idempotencyKey, () => {
      const project = this.project(cmd.projectKey);
      this.checkVersion(project.version, cmd.expectedVersion);
      if (!project.archivedAt) {
        throw new ConflictError('invalid_transition', 'Project is not archived.');
      }
      project.archivedAt = null;
      project.pinned = true;
      project.version += 1;
      return project;
    });
  }

  async createEpic(cmd: CreateEpicCommand): Promise<Epic> {
    return this.once('epic.create', cmd.idempotencyKey, () => {
      const project = this.project(cmd.projectKey);
      this.checkVersion(project.version, cmd.expectedVersion);
      if (project.archivedAt) throw new ConflictError('archived_project', 'Project is archived.');
      if (!cmd.title.trim()) throw new ValidationError('Title is required.');
      project.version += 1;
      project.epics.push({
        id: newIdempotencyKey(),
        title: cmd.title.trim(),
        description: cmd.description,
        position: Math.max(0, ...project.epics.map((e) => e.position)) + 1,
        version: 1,
      });
      return project.epics.at(-1)!;
    });
  }

  async updateEpic(cmd: UpdateEpicCommand): Promise<Epic> {
    return this.once('epic.update', cmd.idempotencyKey, () => {
      const { project, epic } = this.epicOwner(cmd.epicId);
      this.checkVersion(epic.version, cmd.expectedVersion);
      if (project.archivedAt) throw new ConflictError('archived_project', 'Project is archived.');
      if (!cmd.title.trim()) throw new ValidationError('Title is required.');
      epic.title = cmd.title.trim();
      epic.description = cmd.description;
      epic.version += 1;
      this.relinkEpics(project);
      return epic;
    });
  }

  async deleteEpic(cmd: DeleteEpicCommand): Promise<{ deletedEpicId: string; version: number }> {
    return this.once('epic.delete', cmd.idempotencyKey, () => {
      const { project, epic } = this.epicOwner(cmd.epicId);
      this.checkVersion(epic.version, cmd.expectedVersion);
      if (project.archivedAt) throw new ConflictError('archived_project', 'Project is archived.');
      if (this.state.issues.some((i) => !i.parent && i.epicId === epic.id)) {
        throw new ConflictError('epic_not_empty', 'This epic still has issues.');
      }
      project.epics.splice(project.epics.indexOf(epic), 1);
      return { deletedEpicId: epic.id, version: epic.version + 1 };
    });
  }

  async setIssueEpic(cmd: SetIssueEpicCommand): Promise<Issue> {
    return this.once('issue.epic', cmd.idempotencyKey, () => {
      const target = this.state.issues.find((i) => i.id === cmd.issueId || i.key === cmd.issueKey);
      if (!target) throw new ValidationError('Issue not found', 404, 'not_found');
      if (target.parent) throw new ValidationError('Subissues inherit their parent’s epic.');
      this.checkVersion(target.version, cmd.expectedVersion);
      const project = this.project(target.projectKey);
      if (project.archivedAt) throw new ConflictError('archived_project', 'Project is archived.');
      if (cmd.targetEpicId && !project.epics.some((e) => e.id === cmd.targetEpicId)) {
        throw new ValidationError('Choose an epic from this project.');
      }
      target.epicId = cmd.targetEpicId;
      target.version += 1;
      for (const child of this.state.issues.filter((c) => c.parent === target.key)) {
        child.version += 1;
      }
      this.relinkEpics(project);
      return target;
    });
  }

  /**
   * Mirrors the server's guards for scope and prerequisite edits: version, archived project,
   * active run (a simulated run is In progress) and the scope the draft was written against.
   */
  private scopedTarget(cmd: {
    issueId: string;
    issueKey: string;
    expectedVersion: number;
    scopeId: string;
  }) {
    const target = this.state.issues.find((i) => i.id === cmd.issueId || i.key === cmd.issueKey);
    if (!target) throw new ValidationError('Issue not found', 404, 'not_found');
    this.checkVersion(target.version, cmd.expectedVersion);
    this.requireActive(target.projectKey);
    if (target.activeRun || target.state === 'In progress') {
      throw new ConflictError('active_run', 'A simulated run is in progress and locks this issue.');
    }
    if ((target.scopeId ?? '') !== cmd.scopeId) {
      throw new ConflictError('stale_scope', 'The issue scope changed.');
    }
    return target;
  }

  /** Every explicit prerequisite must be Done before work is authorized, started or completed. */
  private requireDependenciesDone(target: Issue) {
    const open = (target.dependencyIds ?? []).some(
      (id) => this.state.issues.find((i) => i.id === id)?.state !== 'Done',
    );
    if (open) throw new ConflictError('dependency_blocked', dependencyBlockedMessage);
  }

  async updateIssueScope(cmd: UpdateIssueScopeCommand): Promise<Issue> {
    return this.once('issue.update', cmd.idempotencyKey, () => {
      const target = this.scopedTarget(cmd);
      const title = cmd.title.trim();
      const length = (s: string) => [...s].length;
      if (
        !title ||
        length(title) > 200 ||
        length(cmd.description) > 20_000 ||
        length(cmd.acceptanceCriteria) > 20_000
      ) {
        throw new ValidationError(
          'The simulation rejected this input as invalid: titles need 1–200 characters. Nothing was saved.',
        );
      }
      const material =
        title !== target.title ||
        cmd.description !== target.description ||
        cmd.acceptanceCriteria !== target.criteria;
      if (material) {
        target.title = title;
        target.description = cmd.description;
        target.criteria = cmd.acceptanceCriteria;
        target.scopeId = newIdempotencyKey();
      }
      target.state = 'Backlog';
      target.blockedReason = null;
      target.version += 1;
      target.events.unshift(
        material ? 'You changed the scope · new scope · returned to Backlog' : 'Returned to Backlog',
      );
      return target;
    });
  }

  async setDependencies(cmd: SetDependenciesCommand): Promise<Issue> {
    return this.once('issue.dependencies', cmd.idempotencyKey, () => {
      const ids = cmd.requiresIssueIds;
      const target = this.state.issues.find((i) => i.id === cmd.issueId || i.key === cmd.issueKey);
      if (
        new Set(ids).size !== ids.length ||
        ids.length > 100 ||
        ids.includes(cmd.issueId) ||
        !ids.every((id) =>
          this.state.issues.some((i) => i.id === id && i.projectKey === target?.projectKey),
        )
      ) {
        throw new ValidationError('Choose distinct prerequisites from this project.');
      }
      const issue = this.scopedTarget(cmd);
      // Explicit prerequisites of other issues plus implicit parent -> child completion edges.
      const byId = new Map(this.state.issues.map((i) => [i.id, i]));
      const next = (id: string): string[] => {
        const node = byId.get(id);
        if (!node) return [];
        return [
          ...(id === issue.id ? [] : (node.dependencyIds ?? [])),
          ...this.state.issues
            .filter((c) => c.parentId === id || (Boolean(c.parent) && c.parent === node.key))
            .map((c) => c.id),
        ];
      };
      const seen = new Set<string>();
      const queue = [...ids];
      while (queue.length) {
        const id = queue.shift()!;
        if (id === issue.id) throw new ConflictError('dependency_cycle', dependencyCycleMessage);
        if (seen.has(id)) continue;
        seen.add(id);
        queue.push(...next(id));
      }
      issue.dependencyIds = [...ids].sort();
      issue.state = 'Backlog';
      issue.blockedReason = null;
      issue.version += 1;
      issue.events.unshift('You changed the prerequisites · returned to Backlog');
      return issue;
    });
  }

  constructor(initial?: WorkspaceData) {
    this.state = initial ?? seed();
  }

  attach(data: WorkspaceData) {
    this.state = data;
  }

  async checkReady(): Promise<string> {
    if (import.meta.env.DEV && typeof fetch === 'function') {
      try {
        const res = await fetch('/api/ready');
        if (res.ok && (await res.text()) === 'ready') return 'PostgreSQL ready';
      } catch {
        // Standalone/offline fallback
      }
    }
    return 'Standalone';
  }

  async loadWorkspace(): Promise<WorkspaceData> {
    return this.state;
  }

  async loadProjectBoard(projectKey: string): Promise<BoardSnapshot> {
    const project = this.state.projects.find((p) => p.key === projectKey) ?? this.state.projects[0];
    if (!project) throw new ValidationError('Project not found', 404, 'not_found');
    return {
      project,
      profiles: this.state.agents,
      issues: this.state.issues.filter((i) => i.key.startsWith(project.key + '-')),
    };
  }

  async loadIssue(issueId: string): Promise<Issue | null> {
    return this.state.issues.find((i) => i.id === issueId || i.key === issueId) ?? null;
  }

  async loadIssueRun(issueId: string): Promise<RunProgress | null> {
    const found = await this.loadIssue(issueId);
    if (!found || found.state !== 'In progress') return null;
    return (
      found.run ?? {
        id: `sim-${found.key}`,
        state: 'running',
        progress: 50,
        message: 'Simulated local run',
      }
    );
  }

  async loadArtifacts(issueId?: string): Promise<ArtifactRecord[]> {
    const keys = issueId
      ? this.state.issues
          .filter((i) => (i.id === issueId || i.key === issueId) && i.artifact)
          .map((i) => i.key)
      : this.state.feed;
    return keys
      .map((key) => this.state.issues.find((i) => i.key === key))
      .filter((i): i is Issue => Boolean(i && i.artifact))
      .map((i) => ({
        id: i.artifactId ?? `art-${i.key}`,
        issueId: i.id,
        issueKey: i.key,
        projectKey: i.projectKey,
        name: i.artifact,
        kind: i.type === 'App' ? 'html' : 'markdown',
        currentRevisionId: i.revisions.at(-1)?.id ?? `${i.key}-v${i.revisions.length}`,
        revisions: i.revisions,
      }));
  }

  async loadRevisionFileText(_url: string): Promise<string> {
    return '';
  }

  async loadConversations(): Promise<ConversationsSnapshot> {
    return {
      coordinatorName: this.state.coordinatorName || 'Shorekeeper',
      online: this.state.online,
      primaryId: this.state.primary,
      threads: this.state.threads,
    };
  }

  async loadDecisions(): Promise<PendingDecision[]> {
    return this.state.pending;
  }

  async createIssue(cmd: CreateIssueCommand): Promise<Issue> {
    const cached = this.receipts.get(`create:${cmd.idempotencyKey}`);
    if (cached) return cached;
    const project = this.state.projects.find((p) => p.key === cmd.projectKey);
    if (!project) throw new ValidationError('Project not found', 404, 'not_found');
    this.requireActive(project.key);
    const ids = this.state.issues
      .filter((i) => i.key.startsWith(cmd.projectKey + '-'))
      .map((i) => Number(i.key.split('-')[1]));
    const key = cmd.projectKey + '-' + (Math.max(0, ...ids) + 1);
    const parent = cmd.parentKey ? this.state.issues.find((i) => i.key === cmd.parentKey) : undefined;
    const created = issue(key, cmd.title, 'Backlog', cmd.agent ?? '', cmd.priority ?? 'Medium', {
      description: cmd.description ?? '',
      criteria: cmd.acceptanceCriteria ?? '',
      parent: cmd.parentKey ?? '',
      parentId: cmd.parentId ?? (parent ? parent.id : null),
      epicId: parent ? (parent.epicId ?? null) : (cmd.epicId ?? null),
      epic: parent ? parent.epic : (project.epics.find((e) => e.id === cmd.epicId)?.title ?? ''),
      events: ['You created this issue'],
    });
    this.state.issues.unshift(created);
    project.version += 1;
    const stored = this.state.issues.find((i) => i.key === key)!;
    this.receipts.set(`create:${cmd.idempotencyKey}`, stored);
    return stored;
  }

  async moveIssue(cmd: MoveIssueCommand): Promise<Issue> {
    const cached = this.receipts.get(`move:${cmd.idempotencyKey}`);
    if (cached) return cached;
    const target = this.state.issues.find((i) => i.id === cmd.issueId || i.key === cmd.issueKey);
    if (!target) throw new ValidationError('Issue not found', 404, 'not_found');
    // Moving to Done is the demo's completion, which an archived project still allows.
    if (cmd.status !== 'Done') this.requireActive(target.projectKey);
    const pendingDecision = this.state.pending.some(
      (d) => !d.resolved && !d.readOnly && d.key === target.key,
    );
    const unfinished = this.state.issues.some((c) => c.parent === target.key && c.state !== 'Done');
    const option = boardMove(target, cmd.status, pendingDecision, unfinished);
    if (option.error !== undefined) {
      throw new ConflictError('invalid_transition', option.error);
    }
    // Authorizing, resolving, starting and completing all wait for prerequisites.
    if (target.state !== cmd.status && ['Todo', 'In progress', 'Done'].includes(cmd.status)) {
      if (!(target.state === 'In progress' && cmd.status === 'Todo')) {
        this.requireDependenciesDone(target);
      }
    }
    const issues = this.state.issues;
    const projectKey = target.key.split('-')[0];
    const peers = issues.filter(
      (c) =>
        c !== target &&
        c.parent === target.parent &&
        c.state === cmd.status &&
        c.key.split('-')[0] === projectKey,
    );
    const beforeKey = cmd.beforeKey ?? cmd.nextSiblingId ?? undefined;
    const anchor = beforeKey ? peers.find((c) => c.key === beforeKey) : peers.at(-1);
    if (beforeKey && !anchor) {
      throw new ConflictError('invalid_anchor', 'Move target is no longer valid.');
    }
    if (target.state !== cmd.status) {
      target.events.unshift(option.action + ' · ' + target.state + ' → ' + cmd.status);
      target.state = cmd.status;
    }
    if (anchor) {
      issues.splice(issues.indexOf(target), 1);
      issues.splice(issues.indexOf(anchor) + (beforeKey ? 0 : 1), 0, target);
    }
    target.version += 1;
    this.receipts.set(`move:${cmd.idempotencyKey}`, target);
    return target;
  }

  async setPriority(cmd: SetPriorityCommand): Promise<Issue> {
    const target = this.state.issues.find((i) => i.id === cmd.issueId || i.key === cmd.issueKey);
    if (!target) throw new ValidationError('Issue not found', 404, 'not_found');
    this.requireActive(target.projectKey);
    target.priority = cmd.priority;
    target.version += 1;
    return target;
  }

  async assignIssue(cmd: AssignIssueCommand): Promise<Issue> {
    const cached = this.receipts.get(`assign:${cmd.idempotencyKey}`);
    if (cached) return cached;
    const target = this.state.issues.find((i) => i.id === cmd.issueId || i.key === cmd.issueKey);
    if (!target) throw new ValidationError('Issue not found', 404, 'not_found');
    this.requireActive(target.projectKey);
    this.requireDependenciesDone(target);
    if (cmd.profileName) target.agent = cmd.profileName;
    target.assigneeId = cmd.profileId;
    if (target.state === 'Todo' || target.state === 'Backlog') {
      const from = target.state;
      target.state = 'In progress';
      target.events.unshift('Start simulated run · ' + from + ' → In progress');
    }
    target.version += 1;
    this.receipts.set(`assign:${cmd.idempotencyKey}`, target);
    return target;
  }

  async submitReview(cmd: SubmitReviewCommand): Promise<Issue> {
    const cached = this.receipts.get(`review:${cmd.idempotencyKey}`);
    if (cached) return cached;
    const target = this.state.issues.find((i) => i.id === cmd.issueId || i.key === cmd.issueKey);
    if (!target) throw new ValidationError('Issue not found', 404, 'not_found');
    if (target.state !== 'In review' || cmd.revisionIndex !== target.revisions.length - 1) {
      throw new ConflictError('stale_revision', 'Only the latest revision in review can be judged.');
    }
    const rev = target.revisions[cmd.revisionIndex];
    if (!rev || rev.verdict !== 'Pending') {
      throw new ConflictError('stale_revision', 'This revision already has a recorded verdict.');
    }
    const text = cmd.feedback.trim();
    if (cmd.verdict !== 'accept' && !text) {
      throw new ValidationError('Feedback is required.');
    }
    // Requesting changes starts a follow-up run; other verdicts only record review.
    if (cmd.verdict === 'request_changes') {
      this.requireActive(target.projectKey);
      this.requireDependenciesDone(target);
    }
    const uiVerdict =
      cmd.verdict === 'accept'
        ? 'Accepted'
        : cmd.verdict === 'request_changes'
          ? 'Changes requested'
          : cmd.verdict === 'reject'
            ? 'Rejected'
            : 'Pending';
    if (cmd.verdict !== 'feedback') rev.verdict = uiVerdict;
    if (text) rev.feedback = text;
    target.events.unshift(
      (cmd.verdict === 'feedback' ? 'Feedback' : uiVerdict) +
        ' · v' +
        (cmd.revisionIndex + 1) +
        (text ? ' · ' + text : ''),
    );
    if (cmd.verdict === 'request_changes') {
      target.state = 'Todo';
    }
    target.version += 1;
    this.receipts.set(`review:${cmd.idempotencyKey}`, target);
    return target;
  }

  async completeIssue(cmd: CompleteIssueCommand): Promise<Issue> {
    const cached = this.receipts.get(`complete:${cmd.idempotencyKey}`);
    if (cached) return cached;
    const target = this.state.issues.find((i) => i.id === cmd.issueId || i.key === cmd.issueKey);
    if (!target) throw new ValidationError('Issue not found', 404, 'not_found');
    const pendingDecision = this.state.pending.some(
      (d) => !d.resolved && !d.readOnly && d.key === target.key,
    );
    const unfinished = this.state.issues.some((c) => c.parent === target.key && c.state !== 'Done');
    const option = boardMove(target, 'Done', pendingDecision, unfinished);
    if (option.error !== undefined) {
      throw new ConflictError('completion_blocked', option.error);
    }
    this.requireDependenciesDone(target);
    target.events.unshift(option.action + ' · ' + target.state + ' → Done');
    target.state = 'Done';
    target.version += 1;
    this.receipts.set(`complete:${cmd.idempotencyKey}`, target);
    return target;
  }
}

export function createLocalDataSource(initial?: WorkspaceData): LocalDataSource {
  return new LocalDataSource(initial);
}
