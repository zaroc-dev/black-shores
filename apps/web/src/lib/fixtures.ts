export const stages = [
  'Backlog',
  'Todo',
  'In progress',
  'Blocked',
  'In review',
  'Done',
  'Cancelled',
] as const;
export type Stage = (typeof stages)[number];
export const priorities = ['Urgent', 'High', 'Medium', 'Low', 'None'] as const;
export type Priority = (typeof priorities)[number];

export type RunProgress = {
  id: string;
  state: string;
  progress: number | null;
  message: string;
  /** fixture: in-process demo; fake: deterministic leased adapter; real: provider adapter. */
  adapterOrigin?: 'fixture' | 'fake' | 'real' | null;
  attempt?: number;
  /** Why a queued run cannot start yet, for example missing_capability or wake_required. */
  waitingReason?: string | null;
  endReason?: string | null;
  reconciled?: boolean;
  outputs?: { name: string; digest: string }[];
};

export type RevisionFile = {
  name: string;
  mediaType: string;
  url: string;
  digest: string;
};

export type RevisionReview = {
  id: string;
  revisionId: string;
  verdict: 'feedback' | 'reject' | 'request_changes' | 'accept';
  feedback: string;
  createdAt: string;
  author: string;
};

export type Revision = {
  id?: string;
  number?: number;
  previousId?: string | null;
  runId?: string;
  createdAt?: string;
  verdict: string;
  feedback: string;
  author: string;
  detail: string;
  files?: RevisionFile[];
  reviews?: RevisionReview[];
};

export type Issue = {
  id: string;
  key: string;
  projectKey: string;
  number?: number;
  title: string;
  state: Stage;
  agent: string;
  assigneeId?: string | null;
  priority: string;
  position?: number;
  parent: string;
  parentId?: string | null;
  childIds?: string[];
  /** Effective epic identity; subissues report their root's epic. */
  epicId?: string | null;
  /** Display title of the effective epic. Never used as an identity. */
  epic: string;
  description: string;
  criteria: string;
  /** Current immutable scope; a material edit replaces it with a new one. */
  scopeId?: string;
  /** Stable IDs of same-project prerequisite issues (explicit only; children are not listed). */
  dependencyIds?: string[];
  blockedReason?: string | null;
  activeRun?: boolean;
  run?: RunProgress | null;
  version: number;
  artifact: string;
  artifactId?: string;
  type: string;
  artifactKind?: 'html' | 'markdown';
  currentRevisionId?: string | null;
  revisions: Revision[];
  events: string[];
  comments: { from: string; to: string; text: string }[];
};

export type Epic = {
  id: string;
  title: string;
  description: string;
  position: number;
  version: number;
};

export type PolicyEffect = 'allow' | 'ask' | 'deny';

export type ProjectPolicy = {
  id: string;
  version: number;
  rules: Record<string, PolicyEffect>;
};

export type WorkspaceEvent = {
  seq: number;
  id: string;
  projectKey: string | null;
  issueId: string | null;
  aggregateKind: string;
  aggregateId: string;
  aggregateVersion: number;
  actorId: string;
  kind: string;
  payload: Record<string, unknown>;
  correlationId: string;
  createdAt: string;
};

export type PeerMessage = {
  id: string;
  issueId: string;
  senderActorId: string;
  senderName: string;
  recipientActorId: string;
  recipientName: string;
  replyToId: string | null;
  body: string;
  artifactRef: string | null;
  idempotencyKey: string;
  createdAt: string;
};

export type Project = {
  id?: string;
  key: string;
  name: string;
  /** Project description. */
  about: string;
  epics: Epic[];
  archivedAt?: string | null;
  policy?: ProjectPolicy;
  intake: boolean;
  mentions: boolean;
  delivery: string;
  pinned: boolean;
  version: number;
};

export type AgentProfileVersion = {
  id: string;
  number: number;
  role: string;
  instructions: string;
  runtime: string;
  model: string;
  environment: string;
  skillRefs: string[];
  toolRequests: string[];
  authorId: string;
  digest: string;
  createdAt: string;
};

export type AgentAssignmentRecord = {
  assignmentId: string;
  issueId: string;
  issueKey: string;
  issueTitle: string;
  issueStatus: string;
  profileVersion: number;
  profileVersionId: string | null;
  requestedBy: string;
  createdAt: string;
};

export type ProfileDefinition = {
  id: string;
  name: string;
  origin: 'managed' | 'declarative';
  role: string;
  instructions: string;
  runtime: string;
  model: string;
  environment: string;
  skillRefs: string[];
  toolRequests: string[];
  version: number;
  createdBy?: string;
  createdAt?: string;
  updatedAt?: string;
};

export type AgentCreationRequest = {
  id: string;
  definitionId: string;
  definitionVersion: number;
  definitionName: string;
  requestedName: string;
  temporaryIssueId: string | null;
  requestedBy: string;
  state: 'pending' | 'fulfilled' | 'cancelled' | 'failed';
  profileId: string | null;
  fulfilledBy: string | null;
  fulfilledGeneration: number | null;
  error: string | null;
  createdAt: string;
  fulfilledAt: string | null;
};

export type AgentProfile = {
  id?: string;
  actorId?: string;
  avatar?: string;
  origin?: 'managed' | 'declarative' | 'fixture';
  definitionId?: string | null;
  temporaryIssueId?: string | null;
  createdByActorId?: string | null;
  createdByGeneration?: number | null;
  version?: number;
  currentVersionId?: string | null;
  runtime?: string;
  skillRefs?: string[];
  toolRequests?: string[];
  digest?: string;
  disabled?: boolean;
  versions?: AgentProfileVersion[];
  activity?: AgentAssignmentRecord[];
  name: string;
  role: string;
  model: string;
  env: string;
  prompt: string;
  learning: string;
  active: boolean;
};

export type PendingDecision = {
  id?: string;
  key: string;
  issueId?: string | null;
  scopeId?: string | null;
  projectKey?: string;
  action?: string;
  targetDigest?: string;
  targetSummary?: string;
  requestedBy?: string;
  threadId?: string;
  title: string;
  context: string;
  message: string;
  iteration: number;
  outcome: string;
  resolved: string;
  status?: 'pending' | 'approved' | 'declined' | 'revoked' | 'expired';
  resolvedBy?: string | null;
  resolvedSurface?: 'web' | 'discord' | 'mcp' | 'api' | null;
  resolutionNote?: string;
  policyVersion?: number;
  version?: number;
  expiresAt?: string | null;
  createdAt?: string;
  resolvedAt?: string | null;
  revokedAt?: string | null;
  readOnly?: boolean;
};

/** A coordinator prompt waiting on (or answered by) the owner. Text is provider output. */
export type ConversationApproval = {
  id: string;
  state: 'pending' | 'answering' | 'answered' | 'expired' | 'failed';
  command: string;
  description: string;
  choices: ApprovalChoice[];
  choice?: ApprovalChoice | null;
  decidedBy?: 'owner' | 'auto' | null;
  error?: string | null;
};

export type ApprovalChoice = 'once' | 'session' | 'deny';

/** One tool call of a coordinator run, as untrusted provider previews. */
export type ToolCall = {
  id: string;
  tool: string;
  input: string;
  output?: string | null;
  state: 'running' | 'ok' | 'error';
  durationMs?: number | null;
};

export type ThreadMessage = {
  role: 'owner' | 'coordinator';
  text: string;
  id?: string;
  /** Owner messages: queued, delivering, delivered or failed. Replies: received. */
  state?: 'queued' | 'delivering' | 'delivered' | 'failed' | 'received';
  error?: string | null;
  replyTo?: string | null;
  /** Which adapter produced a reply: hermes (live), fake (test) or fixture. */
  adapter?: string | null;
  approvals?: ConversationApproval[];
  tools?: ToolCall[];
};

export type Turn = {
  text: string;
  reply: string;
  /** Persisted owner message, when the conversation comes from the API. */
  id?: string;
  state?: ThreadMessage['state'];
  error?: string | null;
  replyAdapter?: string | null;
  approvals?: ConversationApproval[];
  tools?: ToolCall[];
};

export type Thread = {
  id: string;
  kind?: 'primary' | 'dedicated';
  title: string;
  archived: boolean;
  /** Autonomous: the coordinator's approval prompts are answered “once” automatically. */
  autoApprove?: boolean;
  draft: string;
  turns: Turn[];
  messages?: ThreadMessage[];
};

export type Skill = {
  name: string;
  scope: string;
  trigger: string;
  text: string;
  status: string;
  version: number;
};

export type Note = {
  project: string;
  title: string;
  text: string;
};

export type Routine = {
  name: string;
  project: string;
  prompt: string;
  trigger: string;
  paused: boolean;
  history: string[];
};

export type CredentialBinding = {
  name: string;
  detail: string;
  active: boolean;
};

export type WorkspaceData = {
  coordinatorName: string;
  /** API mode: an adapter is configured, and whether it is the real coordinator. */
  coordinatorConfigured?: boolean;
  coordinatorLive?: boolean;
  projects: Project[];
  agents: AgentProfile[];
  profileDefinitions?: ProfileDefinition[];
  agentRequests?: AgentCreationRequest[];
  issues: Issue[];
  feed: string[];
  pending: PendingDecision[];
  skills: Skill[];
  notes: Note[];
  routines: Routine[];
  threads: Thread[];
  primary: string;
  context: string;
  online: boolean;
  bindings: CredentialBinding[];
  showWaves: boolean;
};

export function issue(
  key: string,
  title: string,
  state: Stage,
  agent: string,
  priority: string,
  extra: Partial<Issue> = {},
): Issue {
  return {
    id: key,
    key,
    projectKey: key.split('-')[0],
    title,
    state,
    agent,
    priority,
    parent: '',
    epic: '',
    description: '',
    criteria: '',
    version: 1,
    artifact: '',
    type: 'Report',
    revisions: [],
    events: [],
    comments: [],
    ...extra,
  };
}

export const revision = (author: string, detail: string, verdict = 'Pending'): Revision => ({
  author,
  detail,
  verdict,
  feedback: '',
});

export const thread = (id: string, title: string): Thread => ({
  id,
  title,
  archived: false,
  draft: '',
  turns: [],
});

export function emptyWorkspaceData(): WorkspaceData {
  return {
    coordinatorName: 'Shorekeeper',
    projects: [],
    agents: [],
    profileDefinitions: [],
    agentRequests: [],
    issues: [],
    feed: [],
    pending: [],
    skills: [],
    notes: [],
    routines: [],
    threads: [thread('primary', 'Primary conversation')],
    primary: 'primary',
    context: '',
    online: false,
    bindings: [],
    showWaves: true,
  };
}

function epicList(projectKey: string, titles: string[]): Epic[] {
  return titles.map((title, n) => ({
    id: `${projectKey.toLowerCase()}-epic-${n + 1}`,
    title,
    description: '',
    position: n + 1,
    version: 1,
  }));
}

/** Resolves demo issues' epic titles to stable epic identities, inheriting from the root. */
function linkEpics(data: WorkspaceData): WorkspaceData {
  for (const item of data.issues) {
    const root = item.parent ? data.issues.find((r) => r.key === item.parent) : item;
    const project = data.projects.find((p) => p.key === item.projectKey);
    const epic = project?.epics.find((e) => e.title === (root?.epic ?? item.epic));
    item.epicId = epic?.id ?? null;
    item.epic = epic?.title ?? '';
  }
  return data;
}

export function seed(): WorkspaceData {
  return linkEpics({
    coordinatorName: 'Shorekeeper',
    projects: [
      {
        key: 'WEB',
        name: 'Atlas',
        about: 'Analytics and reporting for the web app',
        epics: epicList('WEB', ['Dashboard refresh', 'Data pipeline']),
        intake: true,
        mentions: false,
        delivery: 'Manual review',
        pinned: true,
        version: 1,
      },
      {
        key: 'LAB',
        name: 'Print lab',
        about: 'Mechanical parts and printable prototypes',
        epics: epicList('LAB', ['Desktop setup']),
        intake: false,
        mentions: false,
        delivery: 'Manual review',
        pinned: true,
        version: 1,
      },
      {
        key: 'DAY',
        name: 'Everyday',
        about: 'Weekly shopping, errands and travel',
        epics: [],
        intake: false,
        mentions: false,
        delivery: 'Manual review',
        pinned: true,
        version: 1,
      },
      {
        key: 'UNI',
        name: 'University',
        about: 'Study notes and exam preparation',
        epics: epicList('UNI', ['Algorithms']),
        intake: false,
        mentions: false,
        delivery: 'Manual review',
        pinned: false,
        version: 1,
      },
    ],
    agents: [
      {
        name: 'Shorekeeper',
        role: 'Coordinator',
        model: 'Codex · Astra',
        env: 'Home server',
        prompt: 'Plan with the owner, delegate approved work and surface decisions.',
        learning: 'Ask before waking the desktop, even for a short render.',
        active: true,
      },
      {
        name: 'Mira',
        role: 'Frontend lead',
        model: 'Codex · Sol',
        env: 'Web shell',
        prompt: 'Build accessible, responsive interfaces and provide a reviewable preview.',
        learning: 'For layout reviews, show before and after at the same viewport.',
        active: true,
      },
      {
        name: 'Kaito',
        role: 'Backend lead',
        model: 'Claude · Opus',
        env: 'Web shell',
        prompt: 'Integrate and test API contributions in one worktree.',
        learning: 'Return a stable error code alongside the message.',
        active: true,
      },
      {
        name: 'Echo',
        role: 'Researcher',
        model: 'Ollama · Gemma',
        env: 'Local inference',
        prompt: 'Summarize source material and mark missing evidence.',
        learning: 'Always include unit prices in shopping reports.',
        active: true,
      },
      {
        name: 'Iris',
        role: '3D designer',
        model: 'Antigravity',
        env: 'CAD shell',
        prompt: 'Check dimensions and print clearances.',
        learning: 'Keep printer measurements in millimetres.',
        active: true,
      },
      {
        name: 'Pico',
        role: 'Implementation',
        model: 'Codex · Luna',
        env: 'Web shell',
        prompt: 'Implement one bounded function and its tests.',
        learning: 'Use existing test helpers.',
        active: true,
      },
    ],
    issues: [
      issue('WEB-1', 'Redesign the dashboard', 'In review', 'Mira', 'High', {
        epic: 'Dashboard refresh',
        description:
          'Give the overview more space for the revenue chart. Keep primary navigation accessible on a laptop.',
        criteria: 'Verify the desktop layout and make the chart range selectable.',
        type: 'App',
        artifact: 'Dashboard preview',
        revisions: [revision('Mira', 'Interactive dashboard with weekly and monthly revenue.')],
        events: [
          'Mira submitted v1 · 4 checks passed',
          'Built the dashboard in an isolated worktree',
          'Shorekeeper assigned Mira',
        ],
      }),
      issue('DAY-8', 'Compare this week’s offers', 'In review', 'Echo', 'Medium', {
        artifact: 'Weekly shopping report',
        description: 'Compare the unit prices of rice, chicken and soft drinks.',
        revisions: [revision('Echo', 'The best unit prices from three sample leaflets.')],
        events: ['Echo checked 3 sample leaflets'],
      }),
      issue('WEB-12', 'Build the activity API', 'In progress', 'Kaito', 'High', {
        comments: [
          {
            from: 'Pico',
            to: 'Echo',
            text: 'The reader orders events by ID. Can we reuse that ordering for pagination?',
          },
          {
            from: 'Echo',
            to: 'Pico',
            text: 'Yes. I asked the owner to confirm opaque cursors before I freeze the contract.',
          },
          {
            from: 'Kaito',
            to: 'Shorekeeper',
            text: 'The event reader passed its tests. I’ll integrate both worktrees once the pagination work is ready.',
          },
        ],
        epic: 'Data pipeline',
        description: 'Combine the event reader and pagination worktrees, then test the full response.',
        events: [
          'Kaito is waiting for the pagination contract',
          'Pico returned the event reader worktree',
          'Shorekeeper assigned the backend lead',
        ],
      }),
      issue('WEB-13', 'Implement event reader', 'Done', 'Pico', 'Medium', {
        parent: 'WEB-12',
        epic: 'Data pipeline',
        description: 'Read the project event stream in order.',
      }),
      issue('WEB-14', 'Choose a pagination strategy', 'Blocked', 'Echo', 'High', {
        parent: 'WEB-12',
        epic: 'Data pipeline',
        description: 'Confirm whether to use opaque cursors for activity history.',
      }),
      issue('WEB-15', 'Add CSV export', 'Todo', 'Pico', 'Medium', {
        epic: 'Dashboard refresh',
        description: 'Export the filtered table as a CSV file.',
      }),
      issue('WEB-16', 'Cache daily totals', 'Todo', 'Kaito', 'Low', { epic: 'Data pipeline' }),
      issue('WEB-17', 'Add saved views', 'Backlog', 'Shorekeeper', 'Medium', {
        epic: 'Dashboard refresh',
        description: 'Let people save a filtered view for their next visit.',
      }),
      issue('WEB-18', 'Explore custom date ranges', 'Backlog', '', 'Low'),
      issue('WEB-19', 'Check contrast in dark mode', 'In progress', 'Mira', 'Medium', {
        epic: 'Dashboard refresh',
      }),
      issue('WEB-20', 'Document API conventions', 'Done', 'Kaito', 'Medium', {
        epic: 'Data pipeline',
        artifact: 'API conventions',
        type: 'Note',
        revisions: [
          revision(
            'Kaito',
            'Return structured errors with stable codes. Include a request ID in every response.',
            'Accepted',
          ),
        ],
      }),
      issue('LAB-4', 'Check bracket clearance', 'Blocked', 'Iris', 'High', {
        epic: 'Desktop setup',
        description: 'Use the desktop to render a clearance check for the monitor mount.',
      }),
      issue('LAB-3', 'Prototype the cable guide', 'In review', 'Iris', 'Medium', {
        type: 'Model',
        artifact: 'Cable guide concept',
        revisions: [revision('Iris', 'A 42 mm cable channel with two mounting holes.')],
      }),
      issue('UNI-7', 'Prepare graph theory notes', 'Done', 'Echo', 'Medium', {
        epic: 'Algorithms',
        type: 'Note',
        artifact: 'Graph traversal notes',
        revisions: [
          revision(
            'Echo',
            'Breadth-first search visits adjacent nodes first. Use a queue and mark nodes as visited when enqueuing them.',
            'Accepted',
          ),
        ],
      }),
    ],
    feed: ['WEB-1', 'DAY-8', 'LAB-3', 'UNI-7', 'WEB-20'],
    pending: [
      {
        key: 'LAB-4',
        title: 'Wake the desktop',
        context: 'Print lab',
        message:
          'Iris needs the desktop GPU for one clearance render. Allow one wake request for this iteration?',
        iteration: 2,
        outcome: 'Resume the render on the desktop.',
        resolved: '',
      },
      {
        key: 'WEB-14',
        title: 'Use cursor pagination?',
        context: 'Atlas',
        message: 'Echo recommends opaque cursors so new events do not shift page boundaries.',
        iteration: 1,
        outcome: 'Unblock the activity API work.',
        resolved: '',
      },
      {
        key: 'skill',
        title: 'Review a new skill',
        context: 'Mira',
        message: 'Mira proposed a reusable layout review after two rounds of feedback.',
        iteration: 1,
        outcome: 'Enable the reviewed wording for Atlas.',
        resolved: '',
      },
    ],
    skills: [
      {
        name: 'Visual review',
        scope: 'Atlas',
        trigger: 'When reviewing a layout change',
        text: 'Capture both revisions at the same size. Describe the visible difference and flag any clipped content.',
        status: 'Draft',
        version: 1,
      },
      {
        name: 'Release notes',
        scope: 'Global',
        trigger: 'When preparing a release',
        text: 'Lead with the user-visible change. Summarize checks and any remaining gaps.',
        status: 'Active',
        version: 3,
      },
      {
        name: 'Vault maintenance',
        scope: 'Global',
        trigger: 'When saving a reusable finding',
        text: 'Search for an existing note first. Include tags, aliases and a source link.',
        status: 'Active',
        version: 2,
      },
    ],
    notes: [
      {
        project: 'WEB',
        title: 'Review conventions',
        text: '# Review conventions\n\nAccepting a revision records the owner’s decision. Completing the issue is separate.\n\n#review #acceptance\nKeywords: green check, Freigabe',
      },
      {
        project: 'LAB',
        title: 'Printer measurements',
        text: '# Printer measurements\n\nBuild plate: 220 × 220 mm. Use 0.3 mm clearance for sliding parts.\n\n#printer #dimensions\nKeywords: Drucker, clearance',
      },
      {
        project: 'UNI',
        title: 'Graph traversal',
        text: '# Graph traversal\n\nBFS uses a queue. DFS uses a stack or recursion.\n\n#algorithms #exam\nKeywords: breadth first, depth first',
      },
    ],
    routines: [
      {
        name: 'Weekly discounts',
        project: 'DAY',
        prompt:
          'Compare unit prices at my usual stores and produce a report with sources and validity dates.',
        trigger: 'Sunday · 18:00 Europe/Berlin',
        paused: false,
        history: ['DAY-8'],
      },
      {
        name: 'Investigate failed CI',
        project: 'WEB',
        prompt: 'Inspect the failing check and propose a fix. Keep all changes local.',
        trigger: 'CI failure',
        paused: true,
        history: [],
      },
    ],
    threads: [thread('primary', 'Primary conversation')],
    primary: 'primary',
    context: '',
    online: true,
    bindings: [
      { name: 'Agent account', detail: 'GitHub · Atlas · import issues', active: true },
      { name: 'Local inference', detail: 'Ollama · Home server · inference', active: true },
    ],
    showWaves: true,
  });
}
