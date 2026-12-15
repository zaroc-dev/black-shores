import {
  ConflictError,
  ValidationError,
  type ArtifactRecord,
  type AssignIssueCommand,
  type BoardSnapshot,
  type CompleteIssueCommand,
  type ConversationsSnapshot,
  type CreateIssueCommand,
  type DataSource,
  type MoveIssueCommand,
  type SetPriorityCommand,
  type SubmitReviewCommand,
} from './dataSource';
import {
  issue,
  seed,
  type Issue,
  type PendingDecision,
  type RunProgress,
  type WorkspaceData,
} from './fixtures';
import { boardMove } from './boardMoves';

export const storageKey = 'black-shores.demo.2';

export class LocalDataSource implements DataSource {
  readonly kind = 'local' as const;
  private state: WorkspaceData;
  private receipts = new Map<string, Issue>();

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
      epic: parent ? parent.epic : (cmd.epic ?? ''),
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
    const pendingDecision = this.state.pending.some(
      (d) => !d.resolved && !d.readOnly && d.key === target.key,
    );
    const unfinished = this.state.issues.some((c) => c.parent === target.key && c.state !== 'Done');
    const option = boardMove(target, cmd.status, pendingDecision, unfinished);
    if (option.error !== undefined) {
      throw new ConflictError('invalid_transition', option.error);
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
    target.priority = cmd.priority;
    target.version += 1;
    return target;
  }

  async assignIssue(cmd: AssignIssueCommand): Promise<Issue> {
    const cached = this.receipts.get(`assign:${cmd.idempotencyKey}`);
    if (cached) return cached;
    const target = this.state.issues.find((i) => i.id === cmd.issueId || i.key === cmd.issueKey);
    if (!target) throw new ValidationError('Issue not found', 404, 'not_found');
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
