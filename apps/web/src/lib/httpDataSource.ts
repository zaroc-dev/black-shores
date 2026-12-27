import { CSRF_HEADERS, UNAUTHENTICATED_EVENT } from './auth';
import {
  ConflictError,
  DataSourceError,
  ValidationError,
  dependencyBlockedMessage,
  dependencyCycleMessage,
  type AgentsSnapshot,
  type ArtifactRecord,
  type AssignIssueCommand,
  type BoardSnapshot,
  type CompleteIssueCommand,
  type RunControlCommand,
  type ConflictCode,
  type ConversationsSnapshot,
  type CreateEpicCommand,
  type CreateIssueCommand,
  type CreateProfileDefinitionCommand,
  type CreateProjectCommand,
  type DataSource,
  type DeleteEpicCommand,
  type EventsPage,
  type ProjectLifecycleCommand,
  type PromoteAgentProfileCommand,
  type RequestAgentCommand,
  type ResolveDecisionCommand,
  type RevokeDecisionCommand,
  type SendIssueMessageCommand,
  type SetDependenciesCommand,
  type SetIssueEpicCommand,
  type ToggleAgentProfileCommand,
  type UpdateAgentProfileCommand,
  type UpdateIssueScopeCommand,
  type UpdateEpicCommand,
  type UpdateProfileDefinitionCommand,
  type UpdateProjectCommand,
  type UpdateProjectPolicyCommand,
  type MoveIssueCommand,
  type SetPriorityCommand,
  type SubmitReviewCommand,
  type SendMessageCommand,
  type NewPrimaryCommand,
  type BranchThreadCommand,
  type RetryMessageCommand,
  type DecideApprovalCommand,
  type SetAutonomyCommand,
} from './dataSource';
import {
  emptyWorkspaceData,
  type AgentAssignmentRecord,
  type AgentCreationRequest,
  type AgentProfile,
  type AgentProfileVersion,
  type Epic,
  type Issue,
  type PeerMessage,
  type PendingDecision,
  type ProfileDefinition,
  type Project,
  type ProjectPolicy,
  type Revision,
  type RevisionFile,
  type RevisionReview,
  type RunProgress,
  type Stage,
  type Thread,
  type ThreadMessage,
  type Turn,
  type WorkspaceData,
} from './fixtures';

type ApiStatus = 'backlog' | 'todo' | 'in_progress' | 'blocked' | 'in_review' | 'done' | 'cancelled';

type ApiPriority = 'none' | 'low' | 'medium' | 'high' | 'urgent';

type ApiProject = {
  id: string;
  key: string;
  name: string;
  version: number;
  description?: string;
  archivedAt?: string | null;
  policy?: ProjectPolicy;
};

type ApiEpic = {
  id: string;
  projectKey: string;
  title: string;
  description: string;
  position: number;
  version: number;
};

type ApiProfile = {
  id: string;
  name: string;
};

type ApiAgent = {
  id: string;
  actorId: string;
  name: string;
  avatar: string;
  origin: 'managed' | 'declarative' | 'fixture';
  definitionId: string | null;
  temporaryIssueId: string | null;
  createdByActorId: string | null;
  createdByGeneration: number | null;
  version: number;
  currentVersionId: string | null;
  role: string;
  instructions: string;
  runtime: string;
  model: string;
  environment: string;
  skillRefs: string[];
  toolRequests: string[];
  digest: string;
  disabled: boolean;
  versions: AgentProfileVersion[];
  activity: AgentAssignmentRecord[];
};

type ApiAgentsResponse = {
  coordinator?: {
    bound: boolean;
    actorId: string | null;
    name: string;
    generation: number;
    configured: boolean;
    online: boolean;
  };
  definitions: ProfileDefinition[];
  requests: AgentCreationRequest[];
  agents: ApiAgent[];
};

type ApiIssue = {
  id: string;
  key: string;
  projectKey: string;
  number: number;
  title: string;
  description: string;
  acceptanceCriteria: string;
  scopeId: string;
  status: ApiStatus;
  priority: ApiPriority;
  position: number;
  parentId: string | null;
  childIds: string[];
  dependencyIds?: string[];
  epicId?: string | null;
  epic?: { id: string; title: string } | null;
  assignee: { id: string; name: string } | null;
  blockedReason: string | null;
  activeRun: boolean;
  version: number;
};

type ApiBoardResponse = {
  project: ApiProject;
  profiles: ApiProfile[] | null;
  epics?: ApiEpic[];
  issues: ApiIssue[];
};

type ApiRunResponse = {
  run: RunProgress | null;
};

type ApiRevision = {
  id: string;
  number: number;
  previousId: string | null;
  runId: string;
  producer: string;
  createdAt: string;
  summary: string;
  verdict: 'feedback' | 'reject' | 'request_changes' | 'accept' | null;
  files: RevisionFile[];
  reviews: RevisionReview[];
};

type ApiArtifact = {
  id: string;
  issueId: string;
  issueKey: string;
  projectKey: string;
  name: string;
  kind: 'html' | 'markdown';
  currentRevisionId: string;
  revisions: ApiRevision[];
};

type ApiThread = {
  id: string;
  kind: 'primary' | 'dedicated';
  title: string;
  archivedAt?: string | null;
  autoApprove?: boolean;
  messages: ThreadMessage[];
};

type ApiConversationsResponse = {
  coordinator: {
    name: string;
    online: boolean;
    configured?: boolean;
    live?: boolean;
    adapter?: string | null;
  };
  primaryId: string | null;
  threads: ApiThread[];
};

type ApiDecision = {
  id: string;
  key?: string;
  issueKey?: string;
  issueId?: string | null;
  scopeId?: string | null;
  projectKey?: string;
  context?: string;
  action: string;
  title?: string;
  message?: string;
  outcome?: string;
  consequence?: string;
  targetDigest?: string;
  targetSummary?: string;
  requestedBy?: string;
  threadId?: string;
  iteration?: number;
  policyVersion?: number;
  status?: 'pending' | 'approved' | 'declined' | 'revoked' | 'expired';
  resolved?: string | null;
  resolvedBy?: string | null;
  resolvedSurface?: 'web' | 'discord' | 'mcp' | 'api' | null;
  resolutionNote?: string;
  version?: number;
  expiresAt?: string | null;
  createdAt?: string;
  resolvedAt?: string | null;
  revokedAt?: string | null;
  readOnly?: boolean;
};

type ApiDecisionsResponse = {
  decisions: ApiDecision[];
};

type ApiErrorBody = {
  error?: string;
  message?: string;
  currentVersion?: number;
  revisionId?: string;
  currentRevisionId?: string;
  resolvedSurface?: string;
};

const statusFromApi: Record<ApiStatus, Stage> = {
  backlog: 'Backlog',
  todo: 'Todo',
  in_progress: 'In progress',
  blocked: 'Blocked',
  in_review: 'In review',
  done: 'Done',
  cancelled: 'Cancelled',
};

const statusToApi: Record<Stage, ApiStatus> = {
  Backlog: 'backlog',
  Todo: 'todo',
  'In progress': 'in_progress',
  Blocked: 'blocked',
  'In review': 'in_review',
  Done: 'done',
  Cancelled: 'cancelled',
};

const priorityFromApi: Record<ApiPriority, string> = {
  none: 'None',
  low: 'Low',
  medium: 'Medium',
  high: 'High',
  urgent: 'Urgent',
};

function priorityToApi(priority?: string): ApiPriority {
  const normalized = (priority ?? 'none').trim().toLowerCase();
  if (
    normalized === 'urgent' ||
    normalized === 'high' ||
    normalized === 'medium' ||
    normalized === 'low' ||
    normalized === 'none'
  ) {
    return normalized;
  }
  return 'none';
}

function verdictFromApi(verdict: ApiRevision['verdict']): string {
  switch (verdict) {
    case 'accept':
      return 'Accepted';
    case 'request_changes':
      return 'Changes requested';
    case 'reject':
      return 'Rejected';
    case 'feedback':
      return 'Feedback';
    default:
      return 'Pending';
  }
}

function conflictMessage(code: ConflictCode, body: ApiErrorBody): string {
  switch (code) {
    case 'stale_version':
      return body.currentVersion !== undefined
        ? `This record changed elsewhere (now v${body.currentVersion}). Refreshed to the latest state — review before acting again.`
        : 'This record changed elsewhere. Refreshed to the latest state — review before acting again.';
    case 'stale_revision':
      return 'A newer revision arrived while you were reviewing. Refreshed to the latest revision — review before acting again.';
    case 'idempotency_conflict':
      return 'That request key conflicted with a different payload. Refreshed to the latest state.';
    case 'active_run':
      return 'An active run is in progress and locks this issue. Refreshed to the latest state.';
    case 'stale_scope':
      return 'The issue scope changed. Refreshed to the latest scope.';
    case 'invalid_anchor':
      return 'The board order changed before your move completed. Refreshed to the latest order.';
    case 'invalid_transition':
      return 'That transition is not allowed from the current state. Refreshed to the latest state.';
    case 'completion_blocked':
      return 'Cannot complete issue yet: accept current deliverables and resolve open subissues or blockers.';
    case 'duplicate_project_key':
      return 'Another project already uses that key. Choose a different key.';
    case 'archived_project':
      return 'This project is archived. Restore it before making changes.';
    case 'epic_not_empty':
      return 'This epic still has issues. Move them out of the epic before deleting it.';
    case 'dependency_cycle':
      return dependencyCycleMessage;
    case 'dependency_blocked':
      return dependencyBlockedMessage;
    case 'archived_thread':
      return 'This conversation is archived. Continue on Home or in a new thread.';
    case 'approval_not_pending':
      return 'This request was already answered or is no longer waiting. Showing its current state.';
    case 'stale_primary':
      return 'The Home conversation was already reset elsewhere. Showing the current one.';
    case 'coordinator_unavailable':
      return 'No coordinator is connected to this installation, so the message was not sent. Your draft is kept.';
    case 'not_failed':
      return 'That message is no longer failed. Showing the current state.';
    case 'duplicate_definition_name':
      return 'Another profile definition already uses that name. Choose a distinct name.';
    case 'duplicate_agent_name':
      return 'Another agent identity already uses that name. Choose a distinct name.';
    case 'read_only_declarative':
      return 'Declarative profiles and definitions are read-only in the UI. Edit the source file or export a copy.';
    case 'not_temporary':
      return 'This agent is already a permanent named profile.';
    case 'already_disabled':
      return 'This agent is already disabled.';
    case 'already_enabled':
      return 'This agent is already enabled.';
    case 'temporary_scope_mismatch':
      return 'This temporary specialist is scoped to a different issue. Promote it to a named profile before assigning elsewhere.';
    case 'already_resolved':
      return body.resolvedSurface
        ? `This decision was already resolved on ${body.resolvedSurface}. Refreshed to the latest state.`
        : 'This decision was already resolved elsewhere. Refreshed to the latest state.';
    case 'stale_target_digest':
      return 'The target commit or artifact digest changed since this request was opened. Refreshed to the latest state.';
    case 'decision_expired':
      return 'This decision request expired before it was resolved.';
    case 'decision_not_approved':
      return 'This action requires an approved decision before execution.';
    case 'roster_threshold_unmet':
      return 'Lead delegation requires at least two active specialists on the roster.';
    default:
      return body.message || 'Conflict with current server state. Refreshed to the latest state.';
  }
}

function mapDecision(d: ApiDecision): PendingDecision {
  const key = d.key ?? d.issueKey ?? d.projectKey ?? d.id;
  const projectKey = d.projectKey ?? key.split('-')[0];
  const isFixture = d.readOnly === true || (d.readOnly === undefined && !d.targetDigest);
  return {
    id: d.id,
    key,
    issueId: d.issueId ?? null,
    scopeId: d.scopeId ?? null,
    projectKey,
    action: d.action,
    targetDigest: d.targetDigest,
    targetSummary: d.targetSummary,
    requestedBy: d.requestedBy,
    threadId: d.threadId ?? '',
    title: d.title || d.targetSummary || d.action,
    context: d.context || projectKey,
    message: d.message || d.targetSummary || d.consequence || '',
    iteration: d.iteration ?? 1,
    outcome: d.outcome || d.consequence || '',
    resolved: d.resolved ?? '',
    status: d.status ?? (d.resolved ? 'approved' : 'pending'),
    resolvedBy: d.resolvedBy ?? null,
    resolvedSurface: d.resolvedSurface ?? null,
    resolutionNote: d.resolutionNote ?? '',
    policyVersion: d.policyVersion,
    version: d.version ?? 1,
    expiresAt: d.expiresAt ?? null,
    createdAt: d.createdAt,
    resolvedAt: d.resolvedAt ?? null,
    revokedAt: d.revokedAt ?? null,
    readOnly: isFixture,
  };
}

function mapEpic(e: ApiEpic): Epic {
  return {
    id: e.id,
    title: e.title,
    description: e.description ?? '',
    position: e.position,
    version: e.version,
  };
}

function mapProject(p: ApiProject, epics: ApiEpic[] = []): Project {
  return {
    id: p.id,
    key: p.key,
    name: p.name,
    about: p.description ?? '',
    epics: [...epics].sort((a, b) => a.position - b.position).map(mapEpic),
    archivedAt: p.archivedAt ?? null,
    policy: p.policy,
    intake: false,
    mentions: false,
    delivery: 'Manual review',
    // Archived projects leave normal navigation but stay listed for restore.
    pinned: !p.archivedAt,
    version: p.version,
  };
}

function mapProfile(p: ApiProfile): AgentProfile {
  return {
    id: p.id,
    name: p.name,
    role: 'Fixture specialist',
    model: 'Local fixture',
    env: 'Local sandbox',
    prompt: 'Deterministic local fixture profile. No external provider calls.',
    learning: '',
    active: true,
  };
}

function mapApiAgent(a: ApiAgent): AgentProfile {
  return {
    id: a.id,
    actorId: a.actorId,
    name: a.name,
    avatar: a.avatar,
    origin: a.origin,
    definitionId: a.definitionId,
    temporaryIssueId: a.temporaryIssueId,
    createdByActorId: a.createdByActorId,
    createdByGeneration: a.createdByGeneration,
    version: a.version,
    currentVersionId: a.currentVersionId,
    role: a.role,
    runtime: a.runtime,
    model: a.model || a.runtime || 'Default',
    env: a.environment || 'Local workspace',
    prompt: a.instructions,
    skillRefs: a.skillRefs ?? [],
    toolRequests: a.toolRequests ?? [],
    digest: a.digest,
    disabled: a.disabled,
    versions: a.versions ?? [],
    activity: a.activity ?? [],
    learning: '',
    active: !a.disabled,
  };
}

function mapRevision(r: ApiRevision): Revision {
  const latestFeedback = [...(r.reviews ?? [])]
    .reverse()
    .find((rev) => rev.feedback.trim().length > 0)?.feedback;
  return {
    id: r.id,
    number: r.number,
    previousId: r.previousId,
    runId: r.runId,
    createdAt: r.createdAt,
    author: r.producer,
    detail: r.summary,
    verdict: verdictFromApi(r.verdict),
    feedback: latestFeedback ?? '',
    files: r.files ?? [],
    reviews: r.reviews ?? [],
  };
}

function mapArtifact(a: ApiArtifact): ArtifactRecord {
  return {
    id: a.id,
    issueId: a.issueId,
    issueKey: a.issueKey,
    projectKey: a.projectKey,
    name: a.name,
    kind: a.kind,
    currentRevisionId: a.currentRevisionId,
    revisions: (a.revisions ?? []).map(mapRevision),
  };
}

function mapIssues(apiIssues: ApiIssue[]): Issue[] {
  const sorted = [...apiIssues].sort((a, b) => a.position - b.position || a.number - b.number);
  const idToKey = new Map(sorted.map((item) => [item.id, item.key]));
  return sorted.map((item) => ({
    id: item.id,
    key: item.key,
    projectKey: item.projectKey,
    number: item.number,
    title: item.title,
    state: statusFromApi[item.status] ?? 'Backlog',
    agent: item.assignee?.name ?? '',
    assigneeId: item.assignee?.id ?? null,
    priority: priorityFromApi[item.priority] ?? 'None',
    position: item.position,
    parent: item.parentId ? (idToKey.get(item.parentId) ?? '') : '',
    parentId: item.parentId,
    childIds: item.childIds ?? [],
    dependencyIds: item.dependencyIds ?? [],
    epicId: item.epic?.id ?? item.epicId ?? null,
    epic: item.epic?.title ?? '',
    description: item.description ?? '',
    criteria: item.acceptanceCriteria ?? '',
    scopeId: item.scopeId,
    blockedReason: item.blockedReason,
    activeRun: item.activeRun,
    run: null,
    version: item.version,
    artifact: '',
    type: 'Report',
    revisions: [],
    events: [],
    comments: [],
  }));
}

function attachArtifacts(issues: Issue[], artifacts: ArtifactRecord[]): string[] {
  const byIssueId = new Map<string, ArtifactRecord>();
  const feed: string[] = [];
  for (const artifact of artifacts) {
    if (!byIssueId.has(artifact.issueId)) byIssueId.set(artifact.issueId, artifact);
    if (!feed.includes(artifact.issueKey)) feed.push(artifact.issueKey);
  }
  for (const item of issues) {
    const artifact = byIssueId.get(item.id);
    if (!artifact) continue;
    item.artifact = artifact.name;
    item.artifactId = artifact.id;
    item.artifactKind = artifact.kind;
    item.type = artifact.kind === 'html' ? 'App' : 'Report';
    item.currentRevisionId = artifact.currentRevisionId;
    item.revisions = artifact.revisions;
    const derivedEvents: string[] = [];
    for (const rev of artifact.revisions) {
      derivedEvents.unshift(`${rev.author} submitted v${rev.number ?? '?'} · ${rev.detail}`);
      for (const review of rev.reviews ?? []) {
        const label =
          review.verdict === 'accept'
            ? 'Accepted'
            : review.verdict === 'request_changes'
              ? 'Changes requested'
              : review.verdict === 'reject'
                ? 'Rejected'
                : 'Feedback';
        derivedEvents.unshift(
          `${label} · v${rev.number ?? '?'}${review.feedback ? ' · ' + review.feedback : ''}`,
        );
      }
    }
    item.events = derivedEvents;
  }
  return feed;
}

function mapThread(t: ApiThread): Thread {
  const turns: Turn[] = [];
  const byId = new Map<string, Turn>();
  for (const msg of t.messages ?? []) {
    if (msg.role === 'owner') {
      const turn: Turn = {
        text: msg.text,
        reply: '',
        id: msg.id,
        state: msg.state,
        error: msg.error ?? null,
        approvals: msg.approvals ?? [],
        tools: msg.tools ?? [],
      };
      turns.push(turn);
      if (msg.id) byId.set(msg.id, turn);
      continue;
    }
    // Replies belong to the message that asked, even when later messages were sent first.
    const asked = msg.replyTo ? byId.get(msg.replyTo) : undefined;
    if (asked && !asked.reply) {
      asked.reply = msg.text;
      asked.replyAdapter = msg.adapter ?? null;
    } else {
      turns.push({ text: '', reply: msg.text, replyAdapter: msg.adapter ?? null });
    }
  }
  return {
    id: t.id,
    kind: t.kind,
    title: t.title,
    archived: Boolean(t.archivedAt),
    autoApprove: Boolean(t.autoApprove),
    draft: '',
    turns,
    messages: t.messages ?? [],
  };
}

function mapThreads(resp: ApiConversationsResponse): Thread[] {
  return (resp.threads ?? []).map(mapThread);
}

export class HttpDataSource implements DataSource {
  readonly kind = 'http' as const;
  private fileCache = new Map<string, string>();

  private async requestJson<T>(path: string, init?: RequestInit): Promise<T> {
    let response: Response;
    try {
      response = await fetch(path, {
        ...init,
        credentials: 'same-origin',
        headers: {
          Accept: 'application/json',
          ...CSRF_HEADERS,
          ...(init?.body ? { 'Content-Type': 'application/json' } : {}),
          ...(init?.headers ?? {}),
        },
      });
    } catch (err) {
      throw new DataSourceError(
        err instanceof Error ? `Network error: ${err.message}` : 'Unable to reach local API.',
        0,
        'network_error',
      );
    }

    if (response.ok) {
      try {
        return (await response.json()) as T;
      } catch {
        // The server accepted the request, so a write may have committed. Report it as a
        // transient failure so an explicit retry replays the same idempotency key.
        throw new DataSourceError(
          'The local API response was incomplete. The change may have been saved — retry to confirm.',
          response.status,
          'invalid_response',
        );
      }
    }

    let body: ApiErrorBody = {};
    try {
      body = (await response.json()) as ApiErrorBody;
    } catch {
      // Non-JSON error response
    }

    if (response.status === 401) {
      // The gate shows sign-in; the original command stays retained for an explicit retry.
      if (typeof window !== 'undefined') window.dispatchEvent(new Event(UNAUTHENTICATED_EVENT));
      throw new DataSourceError(
        'Your session ended. Sign in again, then retry. Nothing was saved.',
        401,
        'unauthenticated',
      );
    }

    if (response.status === 409) {
      const knownCodes: ConflictCode[] = [
        'stale_version',
        'stale_revision',
        'idempotency_conflict',
        'active_run',
        'stale_scope',
        'invalid_anchor',
        'invalid_transition',
        'completion_blocked',
        'duplicate_project_key',
        'archived_project',
        'epic_not_empty',
        'dependency_cycle',
        'dependency_blocked',
        'archived_thread',
        'stale_primary',
        'coordinator_unavailable',
        'not_failed',
        'approval_not_pending',
        'duplicate_definition_name',
        'duplicate_agent_name',
        'read_only_declarative',
        'not_temporary',
        'already_disabled',
        'already_enabled',
        'temporary_scope_mismatch',
        'already_resolved',
        'stale_target_digest',
        'decision_expired',
        'decision_not_approved',
        'roster_threshold_unmet',
      ];
      const code: ConflictCode = knownCodes.includes(body.error as ConflictCode)
        ? (body.error as ConflictCode)
        : 'conflict';
      throw new ConflictError(code, conflictMessage(code, body), {
        currentVersion: body.currentVersion,
        revisionId: body.revisionId,
        currentRevisionId: body.currentRevisionId,
      });
    }

    if (response.status === 400 || response.status === 403 || response.status === 404) {
      throw new ValidationError(
        body.message ||
          (body.error === 'invalid_input'
            ? 'The local API rejected this input as invalid (invalid_input). Nothing was saved.'
            : body.error) ||
          `Request rejected (${response.status}).`,
        response.status,
        body.error || 'invalid_input',
      );
    }

    throw new DataSourceError(
      body.message || body.error || `Server error (${response.status}).`,
      response.status,
      body.error || 'server_error',
    );
  }

  async checkReady(): Promise<string> {
    try {
      const res = await fetch('/api/ready');
      if (res.ok && (await res.text()) === 'ready') return 'PostgreSQL ready';
      return 'API unavailable';
    } catch {
      return 'API unreachable';
    }
  }

  async loadProjectBoard(projectKey: string): Promise<BoardSnapshot> {
    const resp = await this.requestJson<ApiBoardResponse>(
      `/api/projects/${encodeURIComponent(projectKey)}/board`,
    );
    return {
      project: mapProject(resp.project, resp.epics ?? []),
      profiles: (resp.profiles ?? []).map(mapProfile),
      issues: mapIssues(resp.issues ?? []),
    };
  }

  async loadIssue(issueId: string): Promise<Issue | null> {
    try {
      const resp = await this.requestJson<ApiIssue | { issue: ApiIssue }>(
        `/api/issues/${encodeURIComponent(issueId)}`,
      );
      const raw = 'issue' in resp ? resp.issue : resp;
      return mapIssues([raw])[0] ?? null;
    } catch (err) {
      if (err instanceof ValidationError && err.status === 404) return null;
      throw err;
    }
  }

  async loadIssueRun(issueId: string): Promise<RunProgress | null> {
    const resp = await this.requestJson<ApiRunResponse>(
      `/api/issues/${encodeURIComponent(issueId)}/run`,
    );
    return resp.run ?? null;
  }

  async loadArtifacts(issueId?: string): Promise<ArtifactRecord[]> {
    const path = issueId ? `/api/issues/${encodeURIComponent(issueId)}/artifacts` : '/api/artifacts';
    const resp = await this.requestJson<{ artifacts: ApiArtifact[] }>(path);
    return (resp.artifacts ?? []).map(mapArtifact);
  }

  async loadRevisionFileText(url: string): Promise<string> {
    const cached = this.fileCache.get(url);
    if (cached !== undefined) return cached;
    const res = await fetch(url, { credentials: 'same-origin' });
    if (res.status === 401 && typeof window !== 'undefined') {
      window.dispatchEvent(new Event(UNAUTHENTICATED_EVENT));
    }
    if (!res.ok) {
      throw new DataSourceError(`Failed to load revision file (${res.status})`, res.status);
    }
    const text = await res.text();
    this.fileCache.set(url, text);
    return text;
  }

  async loadConversations(): Promise<ConversationsSnapshot> {
    const resp = await this.requestJson<ApiConversationsResponse>('/api/conversations');
    return {
      coordinatorName: resp.coordinator?.name || 'Shorekeeper',
      online: Boolean(resp.coordinator?.online),
      configured: Boolean(resp.coordinator?.configured),
      live: Boolean(resp.coordinator?.live),
      primaryId: resp.primaryId || resp.threads?.[0]?.id || 'primary',
      threads: mapThreads(resp),
    };
  }

  async sendMessage(cmd: SendMessageCommand): Promise<{ messageId: string; thread: Thread }> {
    const resp = await this.requestJson<{ messageId: string; thread: ApiThread }>(
      `/api/conversations/${encodeURIComponent(cmd.threadId)}/messages`,
      {
        method: 'POST',
        body: JSON.stringify({ idempotencyKey: cmd.idempotencyKey, text: cmd.text }),
      },
    );
    return { messageId: resp.messageId, thread: mapThread(resp.thread) };
  }

  async newPrimary(cmd: NewPrimaryCommand): Promise<{ primaryId: string }> {
    return this.requestJson<{ primaryId: string }>('/api/conversations/new', {
      method: 'POST',
      body: JSON.stringify({
        idempotencyKey: cmd.idempotencyKey,
        expectedPrimaryId: cmd.expectedPrimaryId,
      }),
    });
  }

  async branchThread(cmd: BranchThreadCommand): Promise<Thread> {
    const resp = await this.requestJson<{ thread: ApiThread }>(
      `/api/conversations/${encodeURIComponent(cmd.sourceThreadId)}/branch`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          title: cmd.title,
          ...(cmd.sourceMessageId ? { sourceMessageId: cmd.sourceMessageId } : {}),
        }),
      },
    );
    return mapThread(resp.thread);
  }

  async retryMessage(cmd: RetryMessageCommand): Promise<Thread> {
    const resp = await this.requestJson<{ thread: ApiThread }>(
      `/api/messages/${encodeURIComponent(cmd.messageId)}/retry`,
      { method: 'POST', body: JSON.stringify({ idempotencyKey: cmd.idempotencyKey }) },
    );
    return mapThread(resp.thread);
  }

  async decideApproval(cmd: DecideApprovalCommand): Promise<Thread> {
    const resp = await this.requestJson<{ thread: ApiThread }>(
      `/api/conversation-approvals/${encodeURIComponent(cmd.approvalId)}/decide`,
      {
        method: 'POST',
        body: JSON.stringify({ idempotencyKey: cmd.idempotencyKey, choice: cmd.choice }),
      },
    );
    return mapThread(resp.thread);
  }

  async setAutonomy(cmd: SetAutonomyCommand): Promise<Thread> {
    const resp = await this.requestJson<{ thread: ApiThread }>(
      `/api/conversations/${encodeURIComponent(cmd.threadId)}/autonomy`,
      {
        method: 'POST',
        body: JSON.stringify({ idempotencyKey: cmd.idempotencyKey, autoApprove: cmd.autoApprove }),
      },
    );
    return mapThread(resp.thread);
  }

  async loadAgents(): Promise<AgentsSnapshot> {
    const resp = await this.requestJson<ApiAgentsResponse>('/api/agents');
    return {
      definitions: resp.definitions ?? [],
      requests: resp.requests ?? [],
      agents: (resp.agents ?? []).map(mapApiAgent),
    };
  }

  async createProfileDefinition(cmd: CreateProfileDefinitionCommand): Promise<ProfileDefinition> {
    const resp = await this.requestJson<{ definition: ProfileDefinition }>('/api/profile-definitions', {
      method: 'POST',
      body: JSON.stringify({
        idempotencyKey: cmd.idempotencyKey,
        expectedVersion: 0,
        name: cmd.name,
        ...(cmd.origin ? { origin: cmd.origin } : {}),
        role: cmd.role,
        instructions: cmd.instructions,
        runtime: cmd.runtime,
        model: cmd.model,
        environment: cmd.environment,
        skillRefs: cmd.skillRefs,
        toolRequests: cmd.toolRequests,
      }),
    });
    return resp.definition;
  }

  async updateProfileDefinition(cmd: UpdateProfileDefinitionCommand): Promise<ProfileDefinition> {
    const resp = await this.requestJson<{ definition: ProfileDefinition }>(
      `/api/profile-definitions/${encodeURIComponent(cmd.definitionId)}/update`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          name: cmd.name,
          role: cmd.role,
          instructions: cmd.instructions,
          runtime: cmd.runtime,
          model: cmd.model,
          environment: cmd.environment,
          skillRefs: cmd.skillRefs,
          toolRequests: cmd.toolRequests,
        }),
      },
    );
    return resp.definition;
  }

  async requestAgent(cmd: RequestAgentCommand): Promise<AgentCreationRequest> {
    const resp = await this.requestJson<{ request: AgentCreationRequest }>(
      `/api/profile-definitions/${encodeURIComponent(cmd.definitionId)}/request-agent`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          ...(cmd.name ? { name: cmd.name } : {}),
          ...(cmd.temporaryIssueId ? { temporaryIssueId: cmd.temporaryIssueId } : {}),
        }),
      },
    );
    return resp.request;
  }

  async updateAgentProfile(cmd: UpdateAgentProfileCommand): Promise<AgentProfile> {
    const resp = await this.requestJson<{ agent: ApiAgent }>(
      `/api/agents/${encodeURIComponent(cmd.profileId)}/update`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          ...(cmd.name ? { name: cmd.name } : {}),
          role: cmd.role,
          instructions: cmd.instructions,
          runtime: cmd.runtime,
          model: cmd.model,
          environment: cmd.environment,
          skillRefs: cmd.skillRefs,
          toolRequests: cmd.toolRequests,
        }),
      },
    );
    return mapApiAgent(resp.agent);
  }

  async promoteAgentProfile(cmd: PromoteAgentProfileCommand): Promise<AgentProfile> {
    const resp = await this.requestJson<{ agent: ApiAgent }>(
      `/api/agents/${encodeURIComponent(cmd.profileId)}/promote`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          ...(cmd.name ? { name: cmd.name } : {}),
          saveDefinition: cmd.saveDefinition ?? true,
        }),
      },
    );
    return mapApiAgent(resp.agent);
  }

  async toggleAgentProfile(cmd: ToggleAgentProfileCommand): Promise<AgentProfile> {
    const action = cmd.disable ? 'disable' : 'enable';
    const resp = await this.requestJson<{ agent: ApiAgent }>(
      `/api/agents/${encodeURIComponent(cmd.profileId)}/${action}`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
        }),
      },
    );
    return mapApiAgent(resp.agent);
  }

  async exportAgentProfile(profileId: string): Promise<Record<string, unknown>> {
    return this.requestJson<Record<string, unknown>>(
      `/api/agents/${encodeURIComponent(profileId)}/export`,
    );
  }

  async updateProjectPolicy(cmd: UpdateProjectPolicyCommand): Promise<Project> {
    const resp = await this.requestJson<{ project: ApiProject }>(
      `/api/projects/${encodeURIComponent(cmd.projectKey)}/policy`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          rules: cmd.rules,
        }),
      },
    );
    return mapProject(resp.project);
  }

  async resolveDecision(cmd: ResolveDecisionCommand): Promise<PendingDecision> {
    const resp = await this.requestJson<{ decision: ApiDecision }>(
      `/api/decisions/${encodeURIComponent(cmd.decisionId)}/resolve`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          choice: cmd.choice,
          targetDigest: cmd.targetDigest,
          surface: cmd.surface ?? 'web',
          ...(cmd.note ? { note: cmd.note } : {}),
        }),
      },
    );
    return mapDecision(resp.decision);
  }

  async revokeDecision(cmd: RevokeDecisionCommand): Promise<PendingDecision> {
    const resp = await this.requestJson<{ decision: ApiDecision }>(
      `/api/decisions/${encodeURIComponent(cmd.decisionId)}/revoke`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          ...(cmd.reason ? { reason: cmd.reason } : {}),
        }),
      },
    );
    return mapDecision(resp.decision);
  }

  async loadEvents(
    opts: { cursor?: number; limit?: number; projectKey?: string; issueId?: string } = {},
  ): Promise<EventsPage> {
    const params = new URLSearchParams();
    if (opts.cursor !== undefined) params.set('cursor', String(opts.cursor));
    if (opts.limit !== undefined) params.set('limit', String(opts.limit));
    if (opts.projectKey) params.set('projectKey', opts.projectKey);
    if (opts.issueId) params.set('issueId', opts.issueId);
    const qs = params.toString();
    return this.requestJson<EventsPage>(qs ? `/api/events?${qs}` : '/api/events');
  }

  async loadIssueMessages(issueId: string): Promise<PeerMessage[]> {
    const resp = await this.requestJson<{ messages: PeerMessage[] }>(
      `/api/issues/${encodeURIComponent(issueId)}/messages`,
    );
    return resp.messages ?? [];
  }

  async sendIssueMessage(cmd: SendIssueMessageCommand): Promise<PeerMessage> {
    const resp = await this.requestJson<{ message: PeerMessage }>(
      `/api/issues/${encodeURIComponent(cmd.issueId)}/messages`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          recipientActorId: cmd.recipientActorId,
          body: cmd.body,
          ...(cmd.replyToId ? { replyToId: cmd.replyToId } : {}),
          ...(cmd.artifactRef ? { artifactRef: cmd.artifactRef } : {}),
        }),
      },
    );
    return resp.message;
  }

  async loadDecisions(): Promise<PendingDecision[]> {
    const resp = await this.requestJson<ApiDecisionsResponse>('/api/decisions');
    return (resp.decisions ?? []).map(mapDecision);
  }

  async loadWorkspace(): Promise<WorkspaceData> {
    const data = emptyWorkspaceData();
    const [projectsResp, artifacts, conversations, decisions, agentsSnap] = await Promise.all([
      // Archived projects stay loaded so the owner can find and restore them.
      this.requestJson<{ projects: ApiProject[] }>('/api/projects?includeArchived=true'),
      this.loadArtifacts(),
      this.loadConversations(),
      this.loadDecisions(),
      this.loadAgents(),
    ]);

    const boards = await Promise.all(
      (projectsResp.projects ?? []).map((p) => this.loadProjectBoard(p.key)),
    );

    const profileMap = new Map<string, AgentProfile>();
    for (const agent of agentsSnap.agents) {
      if (agent.id) profileMap.set(agent.id, agent);
    }
    const allIssues: Issue[] = [];
    const projects: Project[] = [];

    for (const board of boards) {
      projects.push(board.project);
      for (const profile of board.profiles) {
        if (profile.id && !profileMap.has(profile.id)) {
          profileMap.set(profile.id, profile);
        }
      }
      allIssues.push(...board.issues);
    }

    const feed = attachArtifacts(allIssues, artifacts);
    const projectNameByKey = new Map(projects.map((p) => [p.key, p.name]));

    data.coordinatorName = conversations.coordinatorName;
    data.online = conversations.online;
    data.coordinatorConfigured = conversations.configured;
    data.coordinatorLive = conversations.live;
    data.primary = conversations.primaryId;
    data.threads = conversations.threads.length ? conversations.threads : data.threads;
    data.projects = projects;
    data.agents = Array.from(profileMap.values());
    data.profileDefinitions = agentsSnap.definitions;
    data.agentRequests = agentsSnap.requests;
    data.issues = allIssues;
    data.feed = feed;
    data.pending = decisions.map((d) => ({
      ...d,
      context: projectNameByKey.get(d.context) ?? d.context,
    }));

    return data;
  }

  async createIssue(cmd: CreateIssueCommand): Promise<Issue> {
    const resp = await this.requestJson<{ issue: ApiIssue }>(
      `/api/projects/${encodeURIComponent(cmd.projectKey)}/issues`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          title: cmd.title,
          description: cmd.description ?? '',
          acceptanceCriteria: cmd.acceptanceCriteria ?? '',
          priority: priorityToApi(cmd.priority),
          parentId: cmd.parentId ?? null,
          // Only roots name an epic; a subissue derives its root's epic on the server.
          ...(cmd.epicId !== undefined ? { epicId: cmd.epicId } : {}),
        }),
      },
    );
    return mapIssues([resp.issue])[0];
  }

  async createProject(cmd: CreateProjectCommand): Promise<Project> {
    const resp = await this.requestJson<{ project: ApiProject }>('/api/projects', {
      method: 'POST',
      body: JSON.stringify({
        idempotencyKey: cmd.idempotencyKey,
        expectedVersion: 0,
        key: cmd.key,
        name: cmd.name,
        description: cmd.description,
      }),
    });
    return mapProject(resp.project);
  }

  async updateProject(cmd: UpdateProjectCommand): Promise<Project> {
    const resp = await this.requestJson<{ project: ApiProject }>(
      `/api/projects/${encodeURIComponent(cmd.projectKey)}/update`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          name: cmd.name,
          description: cmd.description,
        }),
      },
    );
    return mapProject(resp.project);
  }

  private async projectLifecycle(
    action: 'archive' | 'restore',
    cmd: ProjectLifecycleCommand,
  ): Promise<Project> {
    const resp = await this.requestJson<{ project: ApiProject }>(
      `/api/projects/${encodeURIComponent(cmd.projectKey)}/${action}`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
        }),
      },
    );
    return mapProject(resp.project);
  }

  archiveProject(cmd: ProjectLifecycleCommand): Promise<Project> {
    return this.projectLifecycle('archive', cmd);
  }

  restoreProject(cmd: ProjectLifecycleCommand): Promise<Project> {
    return this.projectLifecycle('restore', cmd);
  }

  async createEpic(cmd: CreateEpicCommand): Promise<Epic> {
    const resp = await this.requestJson<{ epic: ApiEpic; project: ApiProject }>(
      `/api/projects/${encodeURIComponent(cmd.projectKey)}/epics`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          title: cmd.title,
          description: cmd.description,
        }),
      },
    );
    return mapEpic(resp.epic);
  }

  async updateEpic(cmd: UpdateEpicCommand): Promise<Epic> {
    const resp = await this.requestJson<{ epic: ApiEpic }>(
      `/api/epics/${encodeURIComponent(cmd.epicId)}/update`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          title: cmd.title,
          description: cmd.description,
        }),
      },
    );
    return mapEpic(resp.epic);
  }

  async deleteEpic(cmd: DeleteEpicCommand): Promise<{ deletedEpicId: string; version: number }> {
    return this.requestJson<{ deletedEpicId: string; version: number }>(
      `/api/epics/${encodeURIComponent(cmd.epicId)}/delete`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
        }),
      },
    );
  }

  async setIssueEpic(cmd: SetIssueEpicCommand): Promise<Issue> {
    const resp = await this.requestJson<{ issue: ApiIssue; affectedIssues?: ApiIssue[] }>(
      `/api/issues/${encodeURIComponent(cmd.issueId)}/epic`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          epicId: cmd.targetEpicId,
        }),
      },
    );
    return mapIssues([resp.issue])[0];
  }

  async updateIssueScope(cmd: UpdateIssueScopeCommand): Promise<Issue> {
    const resp = await this.requestJson<{ issue: ApiIssue }>(
      `/api/issues/${encodeURIComponent(cmd.issueId)}/update`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          scopeId: cmd.scopeId,
          title: cmd.title,
          description: cmd.description,
          acceptanceCriteria: cmd.acceptanceCriteria,
        }),
      },
    );
    return mapIssues([resp.issue])[0];
  }

  async setDependencies(cmd: SetDependenciesCommand): Promise<Issue> {
    const resp = await this.requestJson<{ issue: ApiIssue }>(
      `/api/issues/${encodeURIComponent(cmd.issueId)}/dependencies`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          scopeId: cmd.scopeId,
          requiresIssueIds: cmd.requiresIssueIds,
        }),
      },
    );
    return mapIssues([resp.issue])[0];
  }

  async moveIssue(cmd: MoveIssueCommand): Promise<Issue> {
    const payload: Record<string, unknown> = {
      idempotencyKey: cmd.idempotencyKey,
      expectedVersion: cmd.expectedVersion,
      status: statusToApi[cmd.status],
      nextSiblingId: cmd.nextSiblingId ?? null,
      action: cmd.action,
      scopeId: cmd.scopeId ?? '',
    };
    if (cmd.reason !== undefined) payload.reason = cmd.reason;
    const resp = await this.requestJson<{ issue: ApiIssue }>(
      `/api/issues/${encodeURIComponent(cmd.issueId)}/move`,
      {
        method: 'POST',
        body: JSON.stringify(payload),
      },
    );
    return mapIssues([resp.issue])[0];
  }

  async setPriority(cmd: SetPriorityCommand): Promise<Issue> {
    const resp = await this.requestJson<{ issue: ApiIssue }>(
      `/api/issues/${encodeURIComponent(cmd.issueId)}/priority`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          priority: priorityToApi(cmd.priority),
        }),
      },
    );
    return mapIssues([resp.issue])[0];
  }

  async assignIssue(cmd: AssignIssueCommand): Promise<Issue> {
    const resp = await this.requestJson<{ issue: ApiIssue }>(
      `/api/issues/${encodeURIComponent(cmd.issueId)}/assign`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          profileId: cmd.profileId,
          scopeId: cmd.scopeId ?? '',
        }),
      },
    );
    return mapIssues([resp.issue])[0];
  }

  async submitReview(cmd: SubmitReviewCommand): Promise<Issue> {
    const resp = await this.requestJson<{ issue: ApiIssue }>(
      `/api/issues/${encodeURIComponent(cmd.issueId)}/reviews`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
          revisionId: cmd.revisionId,
          verdict: cmd.verdict,
          feedback: cmd.feedback.trim(),
        }),
      },
    );
    return mapIssues([resp.issue])[0];
  }

  async completeIssue(cmd: CompleteIssueCommand): Promise<Issue> {
    const resp = await this.requestJson<{ issue: ApiIssue }>(
      `/api/issues/${encodeURIComponent(cmd.issueId)}/complete`,
      {
        method: 'POST',
        body: JSON.stringify({
          idempotencyKey: cmd.idempotencyKey,
          expectedVersion: cmd.expectedVersion,
        }),
      },
    );
    return mapIssues([resp.issue])[0];
  }

  async controlRun(cmd: RunControlCommand): Promise<void> {
    await this.requestJson(`/api/runs/${encodeURIComponent(cmd.runId)}/${cmd.action}`, {
      method: 'POST',
      body: JSON.stringify({ idempotencyKey: cmd.idempotencyKey }),
    });
  }
}

export function createHttpDataSource(): HttpDataSource {
  return new HttpDataSource();
}
