/** Coordinator connection and access, managed by the owner in the browser (ADR-0023). */
import { call } from './auth';

export type CoordinatorAccess = {
  bound: boolean;
  actorId: string | null;
  generation: number;
  activeTokens: number;
  issuedAt: string | null;
};

export type CoordinatorConnection = {
  /** `environment`: set by the server's configuration and read-only here. */
  source: 'none' | 'browser' | 'environment';
  editable: boolean;
  configDirSet: boolean;
  adapter: string | null;
  url: string | null;
  keyStored: boolean;
  name: string;
  online: boolean;
  version: number;
  access: CoordinatorAccess;
  mcpUrl: string | null;
};

export type ConnectionCheck = {
  reachable: boolean;
  authorized: boolean | null;
  detail: string;
};

type Reply = { connection: CoordinatorConnection; check?: ConnectionCheck | null };

export const getConnection = () => call<Reply>('/api/coordinator/connection');

export const saveConnection = (url: string, apiKey: string) =>
  call<Reply>('/api/coordinator/connection', {
    adapter: 'hermes',
    url: url.trim(),
    ...(apiKey.trim() ? { apiKey: apiKey.trim() } : {}),
  });

export const disconnect = () => call<Reply>('/api/coordinator/connection', { adapter: 'none' });

export const testConnection = () => call<Reply>('/api/coordinator/connection/test', {});

/** Issue a new coordinator token; it is returned once and replaces any earlier one. */
export const issueAccess = (generation: number, idempotencyKey: string) =>
  call<{ token: string }>('/api/coordinator/handover', {
    idempotencyKey,
    expectedVersion: generation,
  });

export const revokeAccess = () => call<Reply>('/api/coordinator/access/revoke', {});

/** Hermes configuration that lets the coordinator call Black Shores over MCP. */
export function hermesSnippet(mcpUrl: string) {
  return [
    'mcp_servers:',
    '  black_shores:',
    `    url: "${mcpUrl}"`,
    '    headers:',
    '      Authorization: "Bearer ${BLACK_SHORES_TOKEN}"',
    '      X-Requested-With: "black-shores"',
  ].join('\n');
}
