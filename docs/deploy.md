# Deployment

A deployment runs the API binary directly with its defaults: authentication required and no fixtures. Serve the built UI and proxy `/api/` to the API from the same origin. Keep the API on loopback and PostgreSQL on a private Unix socket.

## Configuration

| Variable | Default | Purpose |
| --- | --- | --- |
| `BS_SOCKET` | — | Directory of the PostgreSQL Unix socket (database `postgres`, user `shores`). |
| `BS_ADDR` | `127.0.0.1:3210` | Loopback listen address. Other addresses are refused. |
| `BS_AUTH_MODE` | `required` | `local_test_stub` is for loopback development only. |
| `BS_FIXTURES` | `off` | `demo` loads example data and the deterministic specialist. Requires the stub; never use it in a deployment. |
| `BS_COOKIE_SECURE` | unset | Set to `1` behind HTTPS so the session cookie is `Secure` and `__Host-` prefixed. |
| `BS_TRUSTED_ORIGINS` | unset | Comma-separated exact origins (`https://host`) accepted in addition to the request `Host`. Needed only if the proxy rewrites `Host`. |

| `BS_COORDINATOR` | unset | `hermes` connects an existing Hermes Agent API server. `fake` is a deterministic test adapter, allowed only with the stub. Unset: messages cannot be sent. |
| `BS_COORDINATOR_URL` | `http://127.0.0.1:8642` | Base URL of the Hermes API server. |
| `BS_COORDINATOR_KEY_FILE` | — | File holding the Hermes `API_SERVER_KEY` (mode 600). Required for `hermes`. |
| `BS_COORDINATOR_NAME` | `Shorekeeper` | Name shown for the coordinator. |

The reverse proxy must pass the original `Host` header (for nginx, `proxy_set_header Host $host;`) so the origin check can compare it with `Origin`. Restrict access to your private network or VPN at the proxy as an additional layer; authentication does not replace it.

## First start

Migrations run on startup. Upgrading an installation that still contains the old built-in example projects removes them, the demo specialist and their fixture runs; other projects are kept.

Then create the owner account in one of two ways:

- Run `black-shores create-setup-token` with the deployment's environment and open the site. Paste the printed token, choose a name and a password of at least 12 characters. The token works once and expires after 60 minutes (`--ttl-minutes` changes this).
- Or pipe a password into `black-shores set-owner-password`. The same command resets a forgotten password and signs out every session.

Sign out and change the password under Settings.

## Coordinator

Black Shores does not start or manage the coordinator. To connect Hermes Agent, enable its API server (`API_SERVER_ENABLED=true` and an `API_SERVER_KEY` of at least 16 characters in its `.env`; Hermes silently skips the API server with a shorter key), restart its gateway, and put the same key in the file named by `BS_COORDINATOR_KEY_FILE`. Each Black Shores thread uses its own Hermes API session, so these conversations do not mix with Discord or other surfaces.

Keep Hermes' `approvals.mode` at `manual` so the coordinator asks before risky commands. Black Shores shows each request in the conversation. Raise `approvals.timeout` in the Hermes `config.yaml` so you have time to answer. Hermes denies a request that is still unanswered when the timeout elapses. Autonomous threads answer requests from Black Shores. They need no Hermes bypass, and Hermes' `approvals.deny` rules and hard blocklist still apply.
