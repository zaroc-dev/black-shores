import type {
  AgentProfile,
  Issue,
  PendingDecision,
  Project,
  Revision,
  RunProgress,
  Stage,
  Thread,
  WorkspaceData,
} from './fixtures';

export type ConflictCode =
  | 'stale_version'
  | 'stale_revision'
  | 'idempotency_conflict'
  | 'active_run'
  | 'stale_scope'
  | 'invalid_anchor'
  | 'invalid_transition'
  | 'completion_blocked'
  | 'conflict';

export class DataSourceError extends Error {
  readonly status: number;
  readonly code: string;
  constructor(message: string, status = 500, code = 'error') {
    super(message);
    this.name = 'DataSourceError';
    this.status = status;
    this.code = code;
  }
}

export class ConflictError extends DataSourceError {
  readonly conflictCode: ConflictCode;
  readonly currentVersion?: number;
  readonly revisionId?: string;
  readonly currentRevisionId?: string;
  constructor(
    conflictCode: ConflictCode,
    message: string,
    extra: {
      currentVersion?: number;
      revisionId?: string;
      currentRevisionId?: string;
    } = {},
  ) {
    super(message, 409, conflictCode);
    this.name = 'ConflictError';
    this.conflictCode = conflictCode;
    this.currentVersion = extra.currentVersion;
    this.revisionId = extra.revisionId;
    this.currentRevisionId = extra.currentRevisionId;
  }
}

export class ValidationError extends DataSourceError {
  constructor(message: string, status = 400, code = 'invalid_input') {
    super(message, status, code);
    this.name = 'ValidationError';
  }
}

export type ArtifactRecord = {
  id: string;
  issueId: string;
  issueKey: string;
  projectKey: string;
  name: string;
  kind: 'html' | 'markdown';
  currentRevisionId: string;
  revisions: Revision[];
};

export type MoveAction =
  'reorder' | 'authorize' | 'withdraw' | 'block' | 'resolve' | 'cancel' | 'reopen';

export type ReviewVerdict = 'feedback' | 'reject' | 'request_changes' | 'accept';

export type CreateIssueCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  projectKey: string;
  title: string;
  description?: string;
  acceptanceCriteria?: string;
  priority?: string;
  parentId?: string | null;
  parentKey?: string;
  epic?: string;
  agent?: string;
};

export type MoveIssueCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  issueId: string;
  issueKey: string;
  status: Stage;
  nextSiblingId?: string | null;
  beforeKey?: string;
  action: MoveAction;
  scopeId?: string;
  reason?: string;
};

export type SetPriorityCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  issueId: string;
  issueKey: string;
  priority: string;
};

export type AssignIssueCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  issueId: string;
  issueKey: string;
  profileId: string;
  profileName?: string;
  scopeId?: string;
};

export type SubmitReviewCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  issueId: string;
  issueKey: string;
  revisionId: string;
  revisionIndex: number;
  verdict: ReviewVerdict;
  feedback: string;
};

export type CompleteIssueCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  issueId: string;
  issueKey: string;
};

export type BoardSnapshot = {
  project: Project;
  profiles: AgentProfile[];
  issues: Issue[];
};

export type ConversationsSnapshot = {
  coordinatorName: string;
  online: boolean;
  primaryId: string;
  threads: Thread[];
};

export interface DataSource {
  readonly kind: 'local' | 'http';
  checkReady(): Promise<string>;
  loadWorkspace(): Promise<WorkspaceData>;
  loadProjectBoard(projectKey: string): Promise<BoardSnapshot>;
  loadIssue(issueId: string): Promise<Issue | null>;
  loadIssueRun(issueId: string): Promise<RunProgress | null>;
  loadArtifacts(issueId?: string): Promise<ArtifactRecord[]>;
  loadRevisionFileText(url: string): Promise<string>;
  loadConversations(): Promise<ConversationsSnapshot>;
  loadDecisions(): Promise<PendingDecision[]>;
  createIssue(cmd: CreateIssueCommand): Promise<Issue>;
  moveIssue(cmd: MoveIssueCommand): Promise<Issue>;
  setPriority(cmd: SetPriorityCommand): Promise<Issue>;
  assignIssue(cmd: AssignIssueCommand): Promise<Issue>;
  submitReview(cmd: SubmitReviewCommand): Promise<Issue>;
  completeIssue(cmd: CompleteIssueCommand): Promise<Issue>;
}

export function newIdempotencyKey(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  return `cmd-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}
