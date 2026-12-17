/** PC-11: Forge accounts, redacted credential bindings, project forge settings, and setup templates. */
import { CSRF_HEADERS, UNAUTHENTICATED_EVENT } from './auth';

export type ForgeProvider = 'github' | 'gitlab';
export type AccountKind = 'dedicated_automation' | 'existing_personal';
export type BindingRole = 'forge_cli' | 'git_https' | 'git_ssh';
export type IntegrationMode =
  'gh_cli' | 'github_app' | 'glab_cli' | 'gitlab_token' | 'git_https' | 'git_ssh';
export type SetupMode = 'gh_cli' | 'github_app' | 'glab_cli' | 'gitlab_token';
export type SecretRefKind =
  'agenix_file' | 'sops_file' | 'broker_cli_profile' | 'env_ref' | 'fake_test_ref';
export type BindingStatus = 'unverified' | 'verified' | 'mismatch' | 'expired' | 'revoked';

export type ForgeAccount = {
  id: string;
  provider: ForgeProvider;
  host: string;
  accountKind: AccountKind;
  expectedAccountId: string;
  accountLogin: string;
  gitAuthorName: string;
  gitAuthorEmail: string;
  gitCommitterName: string;
  gitCommitterEmail: string;
  version: number;
  createdBy: string;
  createdAt: string;
  updatedAt: string;
};

export type RedactedCredentialBinding = {
  id: string;
  accountId: string;
  accountLogin: string;
  accountKind: AccountKind;
  label: string;
  provider: ForgeProvider;
  bindingRole: BindingRole;
  integrationMode: IntegrationMode;
  allowedHost: string;
  expectedAccountId: string;
  secretRefKind: SecretRefKind;
  secretRef: string;
  webhookSecretRef: string | null;
  permittedRepositories: string[];
  capabilities: string[];
  status: BindingStatus;
  setupBlocked: boolean;
  setupBlockedReason: string;
  verifiedAccountId: string | null;
  verifiedAccountLogin: string | null;
  verifiedAt: string | null;
  rotatedAt: string | null;
  rotationCount: number;
  lastUsedAt: string | null;
  lastError: string;
  expiresAt: string | null;
  revokedAt: string | null;
  revokedBy: string | null;
  revokedReason: string;
  version: number;
  createdBy: string;
  createdAt: string;
  updatedAt: string;
};

export type ProjectForgeSettingsData = {
  projectKey: string;
  configured: boolean;
  account: ForgeAccount | null;
  forgeBinding: RedactedCredentialBinding | null;
  gitBinding: RedactedCredentialBinding | null;
  repositoryPath: string;
  setupMode: SetupMode;
  assignmentIntakeEnabled: boolean;
  mentionIntakeEnabled: boolean;
  webhookSecretRef: string | null;
  callbackVerified: boolean;
  setupBlocked: boolean;
  setupBlockedReason: string;
  version: number;
  updatedAt: string | null;
};

export type SetupTemplate = {
  provider: ForgeProvider;
  mode: SetupMode;
  modeLabel: string;
  summary: string;
  projectKey: string | null;
  externalSetupBlocked: boolean;
  blockedReason: string;
  accountRecommendation: string;
  gitTransportNote: string;
  requiredPermissions: { scope: string; access: string; purpose: string }[];
  callbackVerification: {
    required: boolean;
    endpointTemplate: string;
    signatureHeader: string;
    deliveryIdHeader: string;
    algorithm: string;
    secretRefPlaceholder: string;
    steps: string[];
  };
  secretReferences: {
    role: string;
    kind: string;
    exampleRef: string;
    provisioningNote: string;
  }[];
  ownerChecklist: {
    id: string;
    title: string;
    detail: string;
    required: boolean;
    completed: boolean;
  }[];
  renderedTemplate: string;
};

export class ForgeError extends Error {
  constructor(
    public readonly code: string,
    public readonly status: number,
    message?: string,
  ) {
    super(message || forgeErrorMessage(code, status));
    this.name = 'ForgeError';
  }
}

function forgeErrorMessage(code: string, status: number): string {
  switch (code) {
    case 'secret_literal_rejected':
      return 'Raw secret tokens and private keys are rejected. Store only a non-secret reference (e.g. ref://agenix/... or /run/secrets/...).';
    case 'external_setup_blocked':
      return 'External setup is blocked until verified broker credentials are provisioned. No personal CLI login or network call was attempted.';
    case 'account_mismatch':
      return 'Remote account ID did not match expectedAccountId. Blocked with no fallback.';
    case 'binding_expired':
      return 'This credential binding is expired. Rotate and re-verify before use.';
    case 'binding_revoked':
      return 'This credential binding has been revoked and cannot be used.';
    case 'binding_missing':
      return 'The referenced credential secret was not found in the broker. Blocked with no fallback.';
    case 'duplicate_forge_account':
      return 'A forge account with this provider, host, and expected account ID already exists.';
    case 'stale_version':
      return 'This record changed elsewhere. Refreshed to the latest version.';
    case 'archived_project':
      return 'This project is archived. Restore it before changing forge settings.';
    case 'forbidden':
      return 'Only the owner can manage forge accounts and credentials.';
    case 'invalid_input':
      return 'Check the entered host, repository path, email, or secret reference format (must start with ref://, /run/secrets/, agenix:, sops:, or env:).';
    default:
      return `Forge request failed (${code || status}).`;
  }
}

async function forgeCall<T>(path: string, body?: unknown): Promise<T> {
  let res: Response;
  try {
    res = await fetch(path, {
      method: body === undefined ? 'GET' : 'POST',
      credentials: 'same-origin',
      headers: {
        Accept: 'application/json',
        ...CSRF_HEADERS,
        ...(body === undefined ? {} : { 'Content-Type': 'application/json' }),
      },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch {
    throw new ForgeError('network_error', 0, 'The Black Shores API is unreachable.');
  }

  let data: Record<string, unknown> = {};
  try {
    data = (await res.json()) as Record<string, unknown>;
  } catch {
    // Non-JSON body
  }

  if (res.status === 401 && typeof window !== 'undefined') {
    window.dispatchEvent(new Event(UNAUTHENTICATED_EVENT));
  }

  if (!res.ok) {
    const code = typeof data.error === 'string' ? data.error : '';
    const detail = typeof data.message === 'string' ? data.message : undefined;
    throw new ForgeError(code, res.status, detail);
  }

  return data as T;
}

export const listForgeAccounts = () => forgeCall<{ accounts: ForgeAccount[] }>('/api/forge/accounts');

export const createForgeAccount = (input: {
  idempotencyKey: string;
  expectedVersion: 0;
  provider: ForgeProvider;
  host: string;
  accountKind: AccountKind;
  expectedAccountId: string;
  accountLogin: string;
  gitAuthorName: string;
  gitAuthorEmail: string;
  gitCommitterName: string;
  gitCommitterEmail: string;
}) => forgeCall<{ account: ForgeAccount }>('/api/forge/accounts', input);

export const listCredentialBindings = () =>
  forgeCall<{ bindings: RedactedCredentialBinding[] }>('/api/forge/bindings');

export const createCredentialBinding = (input: {
  idempotencyKey: string;
  expectedVersion: 0;
  accountId: string;
  label: string;
  bindingRole: BindingRole;
  integrationMode: IntegrationMode;
  allowedHost: string;
  secretRefKind: SecretRefKind;
  secretRef: string;
  webhookSecretRef?: string | null;
  permittedRepositories: string[];
  capabilities: string[];
  expiresAt?: string | null;
}) => forgeCall<{ binding: RedactedCredentialBinding }>('/api/forge/bindings', input);

export const verifyCredentialBinding = (id: string, idempotencyKey: string, expectedVersion: number) =>
  forgeCall<{ binding: RedactedCredentialBinding }>(
    `/api/forge/bindings/${encodeURIComponent(id)}/verify`,
    {
      idempotencyKey,
      expectedVersion,
    },
  );

export const rotateCredentialBinding = (
  id: string,
  input: {
    idempotencyKey: string;
    expectedVersion: number;
    secretRef: string;
    expiresAt?: string | null;
  },
) =>
  forgeCall<{ binding: RedactedCredentialBinding }>(
    `/api/forge/bindings/${encodeURIComponent(id)}/rotate`,
    input,
  );

export const revokeCredentialBinding = (
  id: string,
  input: { idempotencyKey: string; expectedVersion: number; reason?: string },
) =>
  forgeCall<{ binding: RedactedCredentialBinding }>(
    `/api/forge/bindings/${encodeURIComponent(id)}/revoke`,
    input,
  );

export const getProjectForgeSettings = (projectKey: string) =>
  forgeCall<{ settings: ProjectForgeSettingsData }>(
    `/api/projects/${encodeURIComponent(projectKey)}/forge-settings`,
  );

export const updateProjectForgeSettings = (
  projectKey: string,
  input: {
    idempotencyKey: string;
    expectedVersion: number;
    accountId: string | null;
    forgeBindingId: string | null;
    gitBindingId: string | null;
    repositoryPath: string;
    setupMode: SetupMode;
    assignmentIntakeEnabled: boolean;
    mentionIntakeEnabled: boolean;
    webhookSecretRef: string | null;
    callbackVerified: boolean;
  },
) =>
  forgeCall<{ settings: ProjectForgeSettingsData }>(
    `/api/projects/${encodeURIComponent(projectKey)}/forge-settings`,
    input,
  );

export const getForgeSetupTemplate = (provider: ForgeProvider, mode: SetupMode, projectKey?: string) => {
  const params = new URLSearchParams({ provider, mode });
  if (projectKey) params.set('projectKey', projectKey);
  return forgeCall<{ template: SetupTemplate }>(`/api/forge/setup-template?${params.toString()}`);
};
