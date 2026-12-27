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
| `BS_CONFIG_DIR` | unset | Private directory (mode 700) where the server keeps settings entered in the browser, such as the coordinator key. Without it the coordinator cannot be connected from the browser. |
| `BS_VAULT_DIR` | unset | Absolute path of the shared Markdown vault ([K1](specs/knowledge.md)). Created with mode 700 when missing. Keep it outside project shell mounts and back it up with the database. Without it the Knowledge view reports the vault as unavailable. |
| `BS_COORDINATOR` | unset | `hermes` connects an existing Hermes Agent API server and makes the browser settings read-only. `fake` is a deterministic test adapter, allowed only with the stub. Unset: messages cannot be sent. |
| `BS_COORDINATOR_URL` | `http://127.0.0.1:8642` | Base URL of the Hermes API server. |
| `BS_COORDINATOR_KEY_FILE` | — | File holding the Hermes `API_SERVER_KEY` (mode 600). Required for `hermes`. |
| `BS_COORDINATOR_NAME` | `Shorekeeper` | Name shown for the coordinator. |

The reverse proxy must pass the original `Host` header (for nginx, `proxy_set_header Host $host;`) so the origin check can compare it with `Origin`. Restrict access to your private network or VPN at the proxy as an additional layer; authentication does not replace it.

## First start

Migrations run on startup. Upgrading an installation that still contains the old built-in example projects removes them, the demo specialist and their fixture runs; other projects are kept.

Open the site and create the owner account: choose a name and a password of at least 12 characters. The first visitor becomes the owner, so keep the site behind your private network or access gate until then. Afterwards the page only offers sign-in. `black-shores set-owner-password`, with the password on standard input, resets a forgotten password and signs out every session.

Sign out and change the password under Settings.

## Coordinator

Black Shores does not start or manage the coordinator. To connect Hermes Agent, enable its API server (`API_SERVER_ENABLED=true` and an `API_SERVER_KEY` of at least 16 characters in its `.env`; Hermes silently skips the API server with a shorter key) and restart its gateway. Then open Integrations in Black Shores, enter the API address and the same key, and save. The key is written to `coordinator.key` in `BS_CONFIG_DIR` and never shown again. Alternatively, set `BS_COORDINATOR`, `BS_COORDINATOR_URL` and `BS_COORDINATOR_KEY_FILE`; the page then shows the connection read-only. Each Black Shores thread uses its own Hermes API session, so these conversations do not mix with Discord or other surfaces.

For Hermes to read and act on Black Shores, choose *Give access* on the same page. Black Shores shows a token once, with a line for Hermes' `.env` and an `mcp_servers` entry for its `config.yaml`. Add both and restart the Hermes gateway. The entry points at the API's loopback address; if Hermes runs elsewhere, use the site's `/api/mcp` URL instead. *Replace token* invalidates the previous one and *Revoke access* disables it.

Keep Hermes' `approvals.mode` at `manual` so the coordinator asks before risky commands. Black Shores shows each request in the conversation. Raise `approvals.timeout` in the Hermes `config.yaml` so you have time to answer. Hermes denies a request that is still unanswered when the timeout elapses. Autonomous threads answer requests from Black Shores. They need no Hermes bypass, and Hermes' `approvals.deny` rules and hard blocklist still apply.

## Worker isolation (Ubuntu + standalone Nix)

Until all [environment trial](specs/environments.md#remaining-e7e9-gates) gates pass on the target worker, keep execution restricted to trusted fixtures. On Ubuntu 24.04 homeservers running standalone Nix, host AppArmor setup for `/usr/bin/bwrap` ([black-shores-bwrap](../examples/apparmor/black-shores-bwrap)) is **blocked pending explicit owner risk acceptance** in [open questions](questions.md) because `flags=(unconfined)` + `userns,` on the general `/usr/bin/bwrap` launcher affects every local caller and inherited program, not only Black Shores workers. See [worker-isolation-setup.md](worker-isolation-setup.md) for the conflict preflight, risk-acceptance gate, setup, verification and rollback steps. Never disable `kernel.apparmor_restrict_unprivileged_userns` globally or make `/usr/bin/bwrap` setuid root.
