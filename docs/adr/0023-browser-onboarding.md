# ADR-0023 · Set up the owner and the coordinator from the browser

Status: Accepted

## Context

A fresh installation needed an operator command to print a setup token before anyone could sign in. Connecting Hermes needed environment variables and a key file on the server. Giving Hermes access to Black Shores needed a hand-written API call to the coordinator handover route. The owner wants to do all of this in the browser.

## Decision

While no owner exists, the setup page lets the first visitor choose a name and a password. The claim happens once, inside the transaction that locks the workspace row, so a concurrent second claim gets `409 already_set_up`. Afterwards the page only offers sign-in. A setup token is still accepted when one is sent, and `black-shores set-owner-password` remains for emergency resets. Operators protect the site with a private network or access gate until the owner has claimed it.

The owner connects the coordinator on the Integrations page by entering its API address and key. The server stores the address in `coordinator_connection` and the key in a mode-600 file in the directory named by `BS_CONFIG_DIR`. The key is never stored in the database, written to an event or sent back to the browser. Without `BS_CONFIG_DIR` the page explains what to configure. When `BS_COORDINATOR` is set, the environment wins and the page is read-only.

The same page issues the coordinator's bearer token through the existing handover command. The token is shown once, together with an MCP configuration snippet the owner pastes into Hermes. Replacing the token increments the coordinator generation; revoking it disables the active generation's tokens. Black Shores never edits Hermes' files or restarts it.

The MCP bridge follows the Streamable HTTP conventions Hermes' client expects: each tool declares an `inputSchema`, notifications get `202 Accepted` with no body, and `ping` is answered.

## Consequences

A new installation needs no shell access after it starts. Anyone who reaches the site before the owner can claim it, so the first start belongs behind the deployment's access controls. The key file lives with the server's other private state and must be part of backups that should restore the connection. The Hermes snippet names Hermes; the stored connection keeps the adapter name, so other adapters can be added. See [deployment](../deploy.md#first-start) and [the API](../api.md#coordinator-connection).
