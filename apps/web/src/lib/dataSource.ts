import type {
  AgentCreationRequest,
  AgentProfile,
  Epic,
  Issue,
  PeerMessage,
  PendingDecision,
  PolicyEffect,
  ProfileDefinition,
  Project,
  Revision,
  RunProgress,
  Stage,
  Thread,
  ApprovalChoice,
  WorkspaceData,
  WorkspaceEvent,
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
  | 'duplicate_project_key'
  | 'archived_project'
  | 'epic_not_empty'
  | 'dependency_cycle'
  | 'dependency_blocked'
  | 'archived_thread'
  | 'stale_primary'
  | 'coordinator_unavailable'
  | 'not_failed'
  | 'approval_not_pending'
  | 'duplicate_definition_name'
  | 'duplicate_agent_name'
  | 'read_only_declarative'
  | 'not_temporary'
  | 'already_disabled'
  | 'already_enabled'
  | 'temporary_scope_mismatch'
  | 'already_resolved'
  | 'stale_target_digest'
  | 'decision_expired'
  | 'decision_not_approved'
  | 'roster_threshold_unmet'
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
  /** Root issues only; subissues derive their root's epic and must omit this. */
  epicId?: string | null;
  agent?: string;
};

/** New top-level aggregates use expectedVersion 0 to assert absence. */
export type CreateProjectCommand = {
  idempotencyKey: string;
  expectedVersion: 0;
  key: string;
  name: string;
  description: string;
};

export type UpdateProjectCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  projectKey: string;
  name: string;
  description: string;
};

/** Archive and restore send the envelope only. */
export type ProjectLifecycleCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  projectKey: string;
};

/** Consumes the project's version. */
export type CreateEpicCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  projectKey: string;
  title: string;
  description: string;
};

export type UpdateEpicCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  epicId: string;
  title: string;
  description: string;
};

export type DeleteEpicCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  epicId: string;
};

/** Root issue membership; `targetEpicId` null unassigns. */
export type SetIssueEpicCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  issueId: string;
  issueKey: string;
  targetEpicId: string | null;
};

/**
 * Material scope edit. Pins the issue version and the scope the draft was written against;
 * changed fields create a new immutable scope and return the issue to Backlog.
 */
export type UpdateIssueScopeCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  issueId: string;
  issueKey: string;
  scopeId: string;
  title: string;
  description: string;
  acceptanceCriteria: string;
};

/** Replaces the explicit prerequisite set by stable issue IDs; the scope is unchanged. */
export type SetDependenciesCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  issueId: string;
  issueKey: string;
  scopeId: string;
  requiresIssueIds: string[];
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

export type RunControlCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  issueId: string;
  issueKey: string;
  runId: string;
  action: 'stop' | 'retry' | 'reconcile';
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
  configured?: boolean;
  live?: boolean;
  primaryId: string;
  threads: Thread[];
};

export type SendMessageCommand = { threadId: string; text: string; idempotencyKey: string };
export type NewPrimaryCommand = { expectedPrimaryId: string; idempotencyKey: string };
export type BranchThreadCommand = {
  sourceThreadId: string;
  sourceMessageId?: string;
  title: string;
  idempotencyKey: string;
};
export type RetryMessageCommand = { messageId: string; idempotencyKey: string };
export type DecideApprovalCommand = {
  approvalId: string;
  choice: ApprovalChoice;
  idempotencyKey: string;
};
export type SetAutonomyCommand = { threadId: string; autoApprove: boolean; idempotencyKey: string };

export type AgentsSnapshot = {
  definitions: ProfileDefinition[];
  requests: AgentCreationRequest[];
  agents: AgentProfile[];
};

export type CreateProfileDefinitionCommand = {
  idempotencyKey: string;
  expectedVersion: 0;
  name: string;
  origin?: 'managed' | 'declarative';
  role: string;
  instructions: string;
  runtime: string;
  model: string;
  environment: string;
  skillRefs: string[];
  toolRequests: string[];
};

export type UpdateProfileDefinitionCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  definitionId: string;
  name: string;
  role: string;
  instructions: string;
  runtime: string;
  model: string;
  environment: string;
  skillRefs: string[];
  toolRequests: string[];
};

export type RequestAgentCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  definitionId: string;
  name?: string;
  temporaryIssueId?: string | null;
};

export type UpdateAgentProfileCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  profileId: string;
  name?: string;
  role: string;
  instructions: string;
  runtime: string;
  model: string;
  environment: string;
  skillRefs: string[];
  toolRequests: string[];
};

export type PromoteAgentProfileCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  profileId: string;
  name?: string;
  saveDefinition?: boolean;
};

export type ToggleAgentProfileCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  profileId: string;
  disable: boolean;
};

export type UpdateProjectPolicyCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  projectKey: string;
  rules: Record<string, PolicyEffect>;
};

export type ResolveDecisionCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  decisionId: string;
  choice: 'approve' | 'decline';
  targetDigest: string;
  surface?: 'web' | 'discord' | 'mcp' | 'api';
  note?: string;
};

export type RevokeDecisionCommand = {
  idempotencyKey: string;
  expectedVersion: number;
  decisionId: string;
  reason?: string;
};

export type EventsPage = {
  events: WorkspaceEvent[];
  nextCursor: number;
  hasMore: boolean;
  expiredCursor: boolean;
};

export type SendIssueMessageCommand = {
  idempotencyKey: string;
  issueId: string;
  recipientActorId: string;
  body: string;
  replyToId?: string | null;
  artifactRef?: string | null;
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
  /** Persistent conversations (API only); the browser demo simulates them locally. */
  sendMessage?(cmd: SendMessageCommand): Promise<{ messageId: string; thread: Thread }>;
  newPrimary?(cmd: NewPrimaryCommand): Promise<{ primaryId: string }>;
  branchThread?(cmd: BranchThreadCommand): Promise<Thread>;
  retryMessage?(cmd: RetryMessageCommand): Promise<Thread>;
  decideApproval?(cmd: DecideApprovalCommand): Promise<Thread>;
  setAutonomy?(cmd: SetAutonomyCommand): Promise<Thread>;
  loadAgents?(): Promise<AgentsSnapshot>;
  createProfileDefinition?(cmd: CreateProfileDefinitionCommand): Promise<ProfileDefinition>;
  updateProfileDefinition?(cmd: UpdateProfileDefinitionCommand): Promise<ProfileDefinition>;
  requestAgent?(cmd: RequestAgentCommand): Promise<AgentCreationRequest>;
  updateAgentProfile?(cmd: UpdateAgentProfileCommand): Promise<AgentProfile>;
  promoteAgentProfile?(cmd: PromoteAgentProfileCommand): Promise<AgentProfile>;
  toggleAgentProfile?(cmd: ToggleAgentProfileCommand): Promise<AgentProfile>;
  exportAgentProfile?(profileId: string): Promise<Record<string, unknown>>;
  updateProjectPolicy?(cmd: UpdateProjectPolicyCommand): Promise<Project>;
  resolveDecision?(cmd: ResolveDecisionCommand): Promise<PendingDecision>;
  revokeDecision?(cmd: RevokeDecisionCommand): Promise<PendingDecision>;
  loadEvents?(opts?: {
    cursor?: number;
    limit?: number;
    projectKey?: string;
    issueId?: string;
  }): Promise<EventsPage>;
  loadIssueMessages?(issueId: string): Promise<PeerMessage[]>;
  sendIssueMessage?(cmd: SendIssueMessageCommand): Promise<PeerMessage>;
  loadDecisions(): Promise<PendingDecision[]>;
  createIssue(cmd: CreateIssueCommand): Promise<Issue>;
  moveIssue(cmd: MoveIssueCommand): Promise<Issue>;
  setPriority(cmd: SetPriorityCommand): Promise<Issue>;
  assignIssue(cmd: AssignIssueCommand): Promise<Issue>;
  submitReview(cmd: SubmitReviewCommand): Promise<Issue>;
  completeIssue(cmd: CompleteIssueCommand): Promise<Issue>;
  /** Stop, retry or reconcile a leased run (API only). */
  controlRun?(cmd: RunControlCommand): Promise<void>;
  createProject(cmd: CreateProjectCommand): Promise<Project>;
  updateProject(cmd: UpdateProjectCommand): Promise<Project>;
  archiveProject(cmd: ProjectLifecycleCommand): Promise<Project>;
  restoreProject(cmd: ProjectLifecycleCommand): Promise<Project>;
  createEpic(cmd: CreateEpicCommand): Promise<Epic>;
  updateEpic(cmd: UpdateEpicCommand): Promise<Epic>;
  deleteEpic(cmd: DeleteEpicCommand): Promise<{ deletedEpicId: string; version: number }>;
  setIssueEpic(cmd: SetIssueEpicCommand): Promise<Issue>;
  updateIssueScope(cmd: UpdateIssueScopeCommand): Promise<Issue>;
  setDependencies(cmd: SetDependenciesCommand): Promise<Issue>;
}

export const dependencyCycleMessage =
  'These prerequisites would create a cycle (an issue would end up waiting on itself, directly, through other prerequisites or through its subissues). Nothing was saved.';

export const dependencyBlockedMessage =
  'Prerequisites are not done yet. Authorizing, starting a run, requesting changes and completing wait until every prerequisite is Done. Nothing was started.';

export function newIdempotencyKey(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  return `cmd-${Date.now()}-${Math.random().toString(36).slice(2, 10)}`;
}
