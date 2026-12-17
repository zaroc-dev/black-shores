/** Owner sign-in against the Black Shores API. Sessions live in an HttpOnly cookie. */

export const CSRF_HEADERS = { 'X-Requested-With': 'black-shores' } as const;
export const UNAUTHENTICATED_EVENT = 'black-shores:unauthenticated';

export type SessionState = {
  mode: 'required' | 'local_test_stub';
  authenticated: boolean;
  setupRequired: boolean;
  actor: { id: string; name: string } | null;
};

export class AuthError extends Error {
  constructor(
    public readonly code: string,
    public readonly status: number,
  ) {
    super(authMessage(code, status));
  }
}

function authMessage(code: string, status: number): string {
  switch (code) {
    case 'invalid_credentials':
      return 'That password is not correct.';
    case 'invalid_setup_token':
      return 'The setup token is invalid, expired or already used.';
    case 'weak_password':
      return 'Use a password of at least 12 characters.';
    case 'already_set_up':
      return 'The owner account is already set up. Sign in instead.';
    case 'too_many_attempts':
      return 'Too many failed attempts. Wait a few minutes and try again.';
    case 'csrf_failed':
    case 'untrusted_origin':
      return 'The request was blocked because it did not come from this site.';
    case 'network_error':
      return 'The Black Shores API is unreachable.';
    default:
      return `Sign-in failed (${code || status}).`;
  }
}

async function call<T>(path: string, body?: unknown): Promise<T> {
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
    throw new AuthError('network_error', 0);
  }
  let json: Record<string, unknown> = {};
  try {
    json = await res.json();
  } catch {
    // Non-JSON error body.
  }
  if (!res.ok) throw new AuthError(String(json.error ?? ''), res.status);
  return json as T;
}

export const getSession = () => call<SessionState>('/api/auth/session');
export const login = (password: string) => call<unknown>('/api/auth/login', { password });
export const setup = (token: string, password: string, name: string) =>
  call<unknown>('/api/auth/setup', { token, password, ...(name.trim() ? { name } : {}) });
export const logout = () => call<unknown>('/api/auth/logout', {});
export const changePassword = (currentPassword: string, newPassword: string) =>
  call<unknown>('/api/auth/password', { currentPassword, newPassword });
