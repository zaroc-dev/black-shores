// PC-10 client for the shared Markdown vault and inbox clarifications. All access checks
// happen on the server; this module only forwards scope and the observed digest.

export interface VaultFile {
  path: string;
  kind: 'note' | 'attachment';
  size: number;
  digest: string;
}

export interface VaultTree {
  scope: string | null;
  roots: string[];
  files: VaultFile[];
}

export interface VaultNote {
  path: string;
  digest: string;
  content: string;
  links: { line: number; path: string | null }[];
  backlinks: { path: string; line: number }[];
  revisions: number;
}

export interface SearchHit {
  path: string;
  line: number;
  heading: string | null;
  excerpt: string;
  term: string;
  digest: string;
}

export interface SearchResult {
  status: 'matched' | 'no_match' | 'partial';
  searchedFiles: number;
  matchedFiles: number;
  results: SearchHit[];
  truncated: boolean;
  unreadable: string[];
}

export interface VaultRevision {
  id: string;
  number: number;
  digest: string;
  origin: 'owner' | 'agent' | 'external' | 'restore' | 'review';
  actorId: string | null;
  actorName: string | null;
  sourceRef: string;
  restoredFromId: string | null;
  recordedAt: string;
}

export interface WriteConflict {
  error: 'digest_conflict';
  conflictId: string;
  path: string;
  currentDigest: string | null;
  currentContent: string | null;
  proposedContent: string;
}

export interface Clarification {
  id: string;
  issueId: string;
  issueKey: string;
  issueTitle: string;
  questionKey: string;
  question: string;
  checkedRefs: { path: string; line: number; digest: string; excerpt: string; stale: boolean }[];
  askedByName: string;
  state: 'open' | 'answered';
  answer: string | null;
  version: number;
}

export interface VaultProposal {
  id: string;
  path: string;
  state: 'pending' | 'approved' | 'rejected' | 'stale';
  digest: string;
  actorName: string;
  content: string;
}

export class KnowledgeError extends Error {
  constructor(
    message: string,
    readonly status: number,
    readonly body: Record<string, unknown>,
  ) {
    super(message);
  }
}

const messages: Record<string, string> = {
  vault_unavailable: 'The vault directory is unavailable. Nothing was read or saved.',
  digest_conflict: 'The note changed since you opened it.',
  invalid_path: 'Use a relative path without hidden or parent folders.',
  unsafe_path: 'Links are not followed in the vault. Choose another path.',
  not_found: 'That note is not available.',
  stale_version: 'This question changed in another tab. Reloaded.',
};

async function request<T>(path: string, body?: unknown): Promise<T> {
  let res: Response;
  try {
    res = await fetch(path, {
      method: body === undefined ? 'GET' : 'POST',
      credentials: 'same-origin',
      headers: {
        Accept: 'application/json',
        'X-Requested-With': 'black-shores',
        ...(body === undefined ? {} : { 'Content-Type': 'application/json' }),
      },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch {
    throw new KnowledgeError('Unable to reach the local API.', 0, {});
  }
  const json = (await res.json().catch(() => ({}))) as Record<string, unknown>;
  if (!res.ok) {
    const code = String(json.error ?? 'error');
    throw new KnowledgeError(messages[code] ?? `Request failed (${code}).`, res.status, json);
  }
  return json as T;
}

function query(params: Record<string, string | undefined>): string {
  const q = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) if (v) q.set(k, v);
  const s = q.toString();
  return s ? `?${s}` : '';
}

function key(prefix: string): string {
  return `${prefix}-${crypto.randomUUID()}`;
}

export const knowledge = {
  tree: (projectKey?: string) => request<VaultTree>(`/api/knowledge/tree${query({ projectKey })}`),
  note: (path: string, projectKey?: string) =>
    request<VaultNote>(`/api/knowledge/note${query({ path, projectKey })}`),
  search: (terms: string[], projectKey?: string) =>
    request<SearchResult>('/api/knowledge/search', { terms, ...(projectKey ? { projectKey } : {}) }),
  history: (path: string, projectKey?: string) =>
    request<{ revisions: VaultRevision[] }>(`/api/knowledge/history${query({ path, projectKey })}`),
  write: (
    path: string,
    expectedDigest: string | null,
    content: string,
    projectKey?: string,
    idempotencyKey = key('note'),
  ) =>
    request<{ status: string; note: { path: string; digest: string } }>('/api/knowledge/write', {
      idempotencyKey,
      path,
      expectedDigest,
      content,
      ...(projectKey ? { projectKey } : {}),
    }),
  restore: (revisionId: string, expectedDigest: string | null) =>
    request<{ note: { path: string; digest: string } }>('/api/knowledge/restore', {
      idempotencyKey: key('restore'),
      revisionId,
      expectedDigest,
    }),
  clarifications: () => request<{ clarifications: Clarification[] }>('/api/clarifications?state=open'),
  answer: (c: Clarification, answer: string) =>
    request<{ clarification: Clarification }>(`/api/clarifications/${encodeURIComponent(c.id)}/answer`, {
      idempotencyKey: key('answer'),
      expectedVersion: c.version,
      answer,
    }),
  proposals: () => request<{ proposals: VaultProposal[] }>('/api/knowledge/proposals'),
  decide: (p: VaultProposal, verdict: 'approve' | 'reject') =>
    request<{ status: string }>(`/api/knowledge/proposals/${encodeURIComponent(p.id)}/decide`, {
      verdict,
      expectedDigest: p.digest,
    }),
  learnings: (specialistActorId: string) =>
    request<{ learnings: Learning[] }>(
      `/api/learnings?specialist=${encodeURIComponent(specialistActorId)}`,
    ),
  updateLearning: (
    l: Learning,
    change: Partial<Pick<Learning, 'state'>> & { preferredAction?: string },
  ) =>
    request<{ learning: Learning }>(`/api/learnings/${encodeURIComponent(l.id)}/update`, {
      expectedVersion: l.version,
      ...change,
    }),
  skillDrafts: () => request<{ drafts: SkillDraft[] }>('/api/skills/drafts'),
  reviseSkill: (d: SkillDraft, instructions: string) =>
    request<{ draft: SkillDraft }>(`/api/skills/drafts/${encodeURIComponent(d.id)}/revise`, {
      expectedDigest: d.current.digest,
      trigger: d.current.trigger,
      instructions,
    }),
  reviewSkill: (d: SkillDraft, verdict: 'approve' | 'dismiss') =>
    request<{ draft: SkillDraft }>(`/api/skills/drafts/${encodeURIComponent(d.id)}/review`, {
      expectedDigest: d.current.digest,
      verdict,
    }),
};

/** An agent-drafted skill awaiting owner review; never used at runtime until approved. */
export interface SkillDraft {
  id: string;
  key: string;
  state: 'pending' | 'approved' | 'dismissed';
  projectKey: string | null;
  proposedByName: string;
  evidence: { feedbackRef: string; sourceIssueId: string }[];
  current: { number: number; trigger: string; instructions: string; digest: string };
}

/** A private correction, visible only to its specialist and the owner. */
export interface Learning {
  id: string;
  state: 'active' | 'disabled' | 'retired';
  version: number;
  feedbackRef: string;
  sourceIssueKey: string;
  projectKey: string | null;
  createdAt: string;
  usedBy: number;
  current: { number: number; trigger: string; avoid: string; preferredAction: string };
}
