Axum listens on `http://127.0.0.1:3210` by default. Set `BS_ADDR` to another loopback address, such as `127.0.0.1:0` in tests. Non-loopback addresses are refused; remote access goes through a same-origin reverse proxy. `GET /api/ready` returns `200 ready` once schema migration 15 is applied, or `503 unavailable`. Use same-origin `/api` paths. JSON responses use HTTP 200 on success. IDs are opaque strings. Examples abbreviate IDs. The server derives the acting principal from the verified session cookie, authenticated `Authorization: Bearer <token>` service token (or, in the loopback development stub, the installation owner). Never send an `actor` or `role` field or trust request headers; unknown mutation fields return `400 invalid_input`, and a disabled actor is rejected with `403 forbidden` on reads and before command receipt lookup or replay.

## Authentication

With `BS_AUTH_MODE=required` (the default), every route except `GET /api/ready`, `GET /api/auth/session` and the sign-in routes below returns `401 {"error":"unauthenticated"}` without a valid session. `BS_AUTH_MODE=local_test_stub` disables sign-in for loopback development and fixture tests only.

Every non-GET request must send `X-Requested-With: black-shores` (`403 csrf_failed` otherwise). When the browser sends `Origin`, it must match the request `Host` or an entry of `BS_TRUSTED_ORIGINS` (`403 untrusted_origin`). Sessions use an HttpOnly, `SameSite=Strict` cookie (`__Host-bs_session` with `BS_COOKIE_SECURE=1`, otherwise `bs_session`). They expire after 30 days, or 7 days without use. Only SHA-256 digests of session and setup tokens are stored; passwords are stored as Argon2id hashes.

| Route | Body | Result |
| --- | --- | --- |
| `GET /api/auth/session` | — | `{"mode":"required","authenticated":false,"setupRequired":true,"actor":null}` |
| `POST /api/auth/setup` | `{"password":"…","name":"Ada"}` | While no owner exists, the first caller becomes the owner and is signed in. An optional `token` from `create-setup-token` is checked when sent. `401 invalid_setup_token`, `409 already_set_up`, `400 weak_password` (fewer than 12 characters) |
| `POST /api/auth/login` | `{"password":"…"}` | Sets the session cookie. `401 invalid_credentials`; `429 too_many_attempts` after 10 failures in 10 minutes |
| `POST /api/auth/logout` | `{}` | Revokes the current session and clears the cookie |
| `POST /api/auth/password` | `{"currentPassword":"…","newPassword":"…"}` | Changes the password, revokes all other sessions and issues a new cookie |

Operators can still run `black-shores create-setup-token [--ttl-minutes N]` (default 60) to print a setup token, or `black-shores set-owner-password` with the password on standard input to set or reset it directly; a reset revokes every session.

## Board

- `GET /api/projects` returns `{"projects":[...]}` sorted by descending `key`, active projects only by default. Pass exact `?includeArchived=true` to include archived projects; any other query string returns `400 invalid_input`. Empty results return `{"projects":[]}` (never `null`). Seed keys are `WEB` and `SHOP`.
- `GET /api/projects/{key}` returns one unwrapped project object, including archived projects. Use project keys in paths.
- `GET /api/projects/{key}/epics` returns `{"project":{...},"epics":[...]}` sorted by ascending `position, id` (works with zero issues and on archived projects; `epics` is `[]` when empty).
- `GET /api/projects/{key}/board` returns `{"project":{...},"profiles":[...],"epics":[...],"issues":[...]}`. `profiles`, `epics` and `issues` are always JSON arrays (`[]` when empty, never `null`). `profiles` lists enabled specialist profiles in the local workspace sorted by `name` then `id` (C collation); disabled specialists are omitted. Issues are flat, including children, sorted by ascending `position, id`. Group by `parentId`, sort each column by ascending `position` and compute progress before filtering. The mixed parent has one done and one blocked child.
- `GET /api/issues/{id}` returns one unwrapped issue object. `WEB-1` starts in review with Dashboard v1. `SHOP-1` has Shopping report v1.

```json
{
  "project": {
    "id": "p",
    "key": "WEB",
    "name": "Atlas",
    "description": "",
    "archivedAt": null,
    "version": 1,
    "policy": {
      "id": "pol",
      "version": 1,
      "rules": {
        "propose_issue": "allow",
        "start_self_proposed": "ask",
        "run_authorized": "allow",
        "create_agent": "deny",
        "change_lead_roster": "deny",
        "message_specialist": "deny",
        "new_provider": "ask",
        "wake_host": "ask",
        "api_spend": "ask",
        "push": "ask",
        "create_pr": "ask",
        "merge": "ask",
        "publish": "ask",
        "deploy": "ask",
        "vault_write": "deny"
      }
    }
  },
  "profiles": [
    {
      "id": "fake",
      "name": "Demo specialist"
    }
  ],
  "epics": [
    {
      "id": "e",
      "projectKey": "WEB",
      "title": "Foundation",
      "description": "",
      "position": 1,
      "version": 1
    }
  ],
  "issues": [
    {
      "id": "i",
      "key": "WEB-1",
      "projectKey": "WEB",
      "number": 1,
      "title": "Improve dashboard",
      "description": "",
      "acceptanceCriteria": "",
      "scopeId": "s",
      "status": "in_review",
      "priority": "high",
      "position": 1,
      "parentId": null,
      "childIds": [],
      "dependencyIds": [],
      "epicId": "e",
      "epic": {
        "id": "e",
        "title": "Foundation"
      },
      "assignee": {
        "id": "fake",
        "name": "Demo specialist"
      },
      "blockedReason": null,
      "activeRun": false,
      "version": 3
    }
  ]
}
```

Project `policy` holds the active versioned per-project authority rules (seeded with conservative v1 defaults at project creation and updated via `POST /api/projects/{key}/policy`). On issues, `childIds` and `dependencyIds` are always arrays (`[]` when empty; `dependencyIds` is sorted lexicographically in C collation). `epicId` and `epic` are nullable and report effective membership (stored on root issues only and inherited by direct children). `assignee` is nullable. Status values are `backlog`, `todo`, `in_progress`, `blocked`, `in_review`, `done`, `cancelled`. Priority values are `none`, `low`, `medium`, `high`, `urgent`.

## Commands

POST JSON with a fresh `idempotencyKey` (nonblank, max 200 bytes) and `expectedVersion` per intent. Unknown fields are rejected. Receipt uniqueness is scoped to `(workspace, actor, operation, idempotencyKey)` and hashes the target and full original JSON body semantically (independent of JSON property order). Retrying the identical path and body replays the original HTTP 200 result after verifying the current actor is enabled, even after later edits, without reapplying post-state guards or redispatching. Reusing the same key with a different target or body returns `409 idempotency_conflict`. Refresh board and project reads after writes.

Validation bounds: project keys match exact `^[A-Z][A-Z0-9]{0,9}$` (no normalization); project names and epic/issue titles are 1–200 trimmed Unicode characters; descriptions and `acceptanceCriteria` are at most 20,000 characters; IDs and path targets on new mutations are at most 200 bytes; `requiresIssueIds` accepts at most 100 distinct IDs.

Project creation uses `expectedVersion: 0` and starts at version `1`. Epic creation and issue creation consume the project version and increment it once. All other mutations consume and increment their target aggregate's version (and changing a root issue's epic atomically increments the root and every direct child). There is no project hard-delete endpoint; use archive and restore.

| POST path | Example body | Response envelope |
| --- | --- | --- |
| `/api/projects` | `{"idempotencyKey":"p1","expectedVersion":0,"key":"APP","name":"App","description":""}` | `{"project":{...}}` |
| `/api/projects/{key}/update` | `{"idempotencyKey":"pu1","expectedVersion":1,"name":"App v2","description":"Updated"}` | `{"project":{...}}` |
| `/api/projects/{key}/archive` | `{"idempotencyKey":"pa1","expectedVersion":2}` | `{"project":{...}}` |
| `/api/projects/{key}/restore` | `{"idempotencyKey":"pr1","expectedVersion":3}` | `{"project":{...}}` |
| `/api/projects/{key}/epics` | `{"idempotencyKey":"e1","expectedVersion":1,"title":"Foundation","description":""}` | `{"epic":{...},"project":{...}}` |
| `/api/epics/{id}/update` | `{"idempotencyKey":"eu1","expectedVersion":1,"title":"Core","description":"Updated"}` | `{"epic":{...}}` |
| `/api/epics/{id}/delete` | `{"idempotencyKey":"ed1","expectedVersion":2}` | `{"deletedEpicId":"e","version":3}` |
| `/api/projects/{key}/issues` | `{"idempotencyKey":"c1","expectedVersion":1,"title":"Improve layout","description":"","acceptanceCriteria":"","priority":"high","parentId":null,"epicId":null}` | `{"issue":{...}}` |
| `/api/issues/{id}/epic` | `{"idempotencyKey":"ie1","expectedVersion":1,"epicId":"e"}` | `{"issue":{...},"affectedIssues":[...]}` |
| `/api/issues/{id}/update` | `{"idempotencyKey":"iu1","expectedVersion":1,"scopeId":"s","title":"Improve layout","description":"New scope","acceptanceCriteria":"Passes review"}` | `{"issue":{...}}` |
| `/api/issues/{id}/dependencies` | `{"idempotencyKey":"dep1","expectedVersion":2,"scopeId":"s","requiresIssueIds":["i2"]}` | `{"issue":{...}}` |
| `/api/issues/{id}/move` | `{"idempotencyKey":"m1","expectedVersion":1,"status":"todo","nextSiblingId":null,"action":"authorize","scopeId":"s"}` | `{"issue":{...}}` |
| `/api/issues/{id}/priority` | `{"idempotencyKey":"pr2","expectedVersion":2,"priority":"urgent"}` | `{"issue":{...}}` |
| `/api/issues/{id}/assign` | `{"idempotencyKey":"a1","expectedVersion":2,"profileId":"fake","scopeId":"s"}` | `{"issue":{...}}` |
| `/api/issues/{id}/reviews` | `{"idempotencyKey":"r1","expectedVersion":4,"revisionId":"v1","verdict":"request_changes","feedback":"Narrow the sidebar"}` | `{"issue":{...}}` |
| `/api/issues/{id}/complete` | `{"idempotencyKey":"d1","expectedVersion":7}` | `{"issue":{...}}` |

**Projects and epics.** Project `key` and `id` are immutable; `description` is optional on create (defaults to `""`) and required on update. `project.archive` fails with `409 active_run` if any issue in the project has a running run, or `409 archived_project` if already archived; `project.restore` fails with `409 invalid_transition` if the project is already active. Epic `description` is optional on create and required on update. Renaming an epic keeps its stable `id` without rewriting issue scopes. `epic.delete` rejects epics referenced by any issue (`409 epic_not_empty`), never cascades issues, returns `{"deletedEpicId","version"}` (prior version + 1) and records an immutable `epic.deleted` tombstone event and receipt.

**Issue creation and epic membership.** Issue create requires `title`, `idempotencyKey` and `expectedVersion`; defaults are `backlog`, `none`, empty strings and no parent. Only root issues store `epic_id`. When creating a child (`parentId` set), omitting `epicId` inherits the root's epic, explicit `null` is valid only when the root has no epic, and an explicit ID is valid only when it matches the root's epic. Grandchildren, done/cancelled parents, and unknown or cross-project `parentId`/`epicId` return `400 invalid_input`. `POST /api/issues/{id}/epic` requires the `epicId` key (`string` or `null`), targets root issues only, rejects running runs on the root or any direct child (`409 active_run`), atomically increments versions and emits `issue.epic_changed` events for the root and all direct children (`affectedIssues` sorted by `id`, `[]` if none), and does not alter `scopeId`.

**Issue scope updates and dependencies.** `POST /api/issues/{id}/update` pins `expectedVersion` and current `scopeId` (`409 stale_scope` on mismatch) and rejects archived projects and active runs. If trimmed `title`, `description` or `acceptanceCriteria` changed, it appends a new immutable `scope_version` (`number + 1`) and updates `scopeId`; if all three values are unchanged, it keeps the existing `scopeId` without creating a duplicate `scope_version`. In both cases it resets the issue to `backlog`, clears `blockedReason` and increments `version`. Prior scopes, assignments and revisions remain immutable. `POST /api/issues/{id}/dependencies` atomically replaces the issue's explicit same-project dependency set (distinct non-self IDs; unknown or cross-project IDs return `400 invalid_input`), rejects cycles (`409 dependency_cycle`) across explicit `issue -> required issue` edges combined with implicit `parent -> child` completion edges, resets the issue to `backlog` with `blockedReason: null`, and increments `version` without changing `scopeId`. The web client pins both commands to the `version` and `scopeId` its draft started from. It resends the original key and body only to retry an unknown outcome. After a conflict, it keeps the draft and sends a new command only when the owner saves again.

**Board transitions, assignment, reviews and completion.** Move inserts before `nextSiblingId` (omit or `null` to append) within the destination status and same parent. Use `reorder` for same status, `authorize` for `backlog -> todo`, `withdraw` for `todo -> backlog`, `block` with nonblank `reason` for `todo -> blocked`, `resolve` for `blocked -> todo`, `cancel` for open `-> cancelled` and `reopen` for `done`/`cancelled -> backlog`. Always pass `scopeId` on `move` and `assign`. Reordering never creates a scope version. `authorize`, `resolve`, `assign`, `reviews` with `request_changes`, and `complete` require all explicit dependencies to be `done` (`409 dependency_blocked`). Active runs lock moves, scope/dependency edits, epic changes, assign, reviews and complete (priority remains editable during an active run). Use `assign` to start from `todo` or `backlog` with an enabled specialist (`403 forbidden` if the specialist actor is disabled). Poll issue and run every 500 ms until `activeRun` clears, then refresh artifacts. Fixture runs take about two seconds.

Review verdicts are `feedback` (comment only), `reject`, `request_changes` and `accept`. All except `accept` require nonblank `feedback`. Pass the exact displayed `revisionId`. Reviews reject non-head revisions (`409 stale_revision`), revisions produced under an older scope (`409 stale_scope`), and non-`in_review` issues (`409 invalid_transition`). `request_changes` starts a follow-up run on that base revision. `accept` leaves status `in_review`. `complete` requires `in_review` status, no `blockedReason`, no open children (`status` other than `done`/`cancelled`), all explicit dependencies `done` (`409 dependency_blocked`), at least one artifact, and every required artifact's current head revision produced under the issue's current `scopeId` (`409 stale_scope`) with latest non-`feedback` verdict `accept` (otherwise `409 completion_blocked`).

**Archived project behavior (current implementation).** Archived projects remain readable across project, epic, board, issue, run, artifact, revision and file reads. Planning and dispatch mutations (`project.update`, `project.archive`, `epic.create`, `epic.update`, `epic.delete`, `issue.create`, `issue.epic`, `issue.update`, `issue.dependencies`, `issue.priority`, `issue.move`, `issue.assign`, and `reviews` with `verdict: "request_changes"`) return `409 archived_project`. Non-dispatch review verdicts (`feedback`, `accept`, `reject`) on current-scope head revisions and `POST /api/issues/{id}/complete` (when all completion preconditions are satisfied) are not blocked by `archived_project`. Call `POST /api/projects/{key}/restore` to resume planning or dispatch on an archived project.

**Errors.** Responses include `400 {"error":"invalid_input"}`, `403 {"error":"forbidden"}`, `404 {"error":"not_found"}` and `409` conflicts: `{"error":"stale_version","currentVersion":5}`, `{"error":"stale_revision","revisionId":"v1","currentRevisionId":"v2"}`, `{"error":"idempotency_conflict"}`, `{"error":"duplicate_project_key"}`, `{"error":"archived_project"}`, `{"error":"active_run"}`, `{"error":"epic_not_empty"}`, `{"error":"stale_scope"}`, `{"error":"dependency_cycle"}`, `{"error":"dependency_blocked"}`, `{"error":"invalid_anchor"}`, `{"error":"invalid_transition"}` and `{"error":"completion_blocked"}`. Refresh on conflict and require a new explicit decision.

## Evidence

- `GET /api/issues/{id}/run` returns the latest run or `{"run":null}`. A fixture run (`"adapterOrigin":"fixture"`) reports `{"id":"r","state":"running","progress":50,"message":"Building fixture"}` with progress 0–100. A leased run (see [Leased workers](#leased-workers-pc-07)) adds `attempt`, `epoch`, `adapterOrigin`, `workerName`, `manifest`, `manifestDigest`, `previousRunId`, `endReason`, `reconciled`, `quiet`, `outputs` and `events`, and while `queued` a `waitingReason`.
- `GET /api/artifacts` and `GET /api/issues/{id}/artifacts` return the same envelope, newest head first, revisions oldest first. Kinds are `html` and `markdown`. Verdict is `null` until reviewed. Times are UTC. Use the file URL directly in a sandboxed iframe for HTML or fetch as text for Markdown.
- `GET /api/revisions/{id}` returns the single revision object. `GET /api/revisions/{id}/files/{name}` returns retained trusted bytes for that revision only.

```json
{"artifacts":[{"id":"a","issueId":"i","issueKey":"WEB-1","projectKey":"WEB","name":"Dashboard","kind":"html","currentRevisionId":"v1","revisions":[{"id":"v1","number":1,"previousId":null,"runId":"r","producer":"Demo specialist","createdAt":"2026-01-01T10:00:00Z","summary":"Wide sidebar","verdict":null,"files":[{"name":"index.html","mediaType":"text/html","url":"/api/revisions/v1/files/index.html","digest":"sha256hex"}],"reviews":[{"id":"x","revisionId":"v1","verdict":"feedback","feedback":"Looks good","createdAt":"2026-01-01T10:01:00Z","author":"Owner"}]}]}]}
```

## Home conversations and decisions

Conversations persist in PostgreSQL. `GET /api/conversations` returns the coordinator status, the active primary thread and every thread, newest first, archived ones last:

```json
{"coordinator":{"name":"Shorekeeper","configured":true,"adapter":"hermes","live":true,"online":true},
 "primaryId":"t1",
 "threads":[{"id":"t1","kind":"primary","title":"Home","archivedAt":null,"createdAt":"…","sourceThreadId":null,"autoApprove":false,
   "messages":[{"id":"m1","seq":1,"role":"owner","text":"Clean the build","state":"delivered","error":null,"replyTo":null,"adapter":null,"createdAt":"…",
                "approvals":[{"id":"a1","state":"answered","command":"rm -rf build/","description":"recursive delete","choices":["once","session","deny"],
                              "choice":"once","decidedBy":"owner","decidedAt":"…","error":null,"createdAt":"…"}],
                "tools":[{"id":"c1","tool":"terminal","input":"ls -la","output":"total 0","state":"ok","durationMs":1250}]},
               {"id":"m2","seq":2,"role":"coordinator","text":"…","state":"received","error":null,"replyTo":"m1","adapter":"hermes","createdAt":"…","approvals":[],"tools":[]}]}]}
```

`live` is true only for a real coordinator adapter; replies from the test adapter carry `adapter: "fake"` and fixture transcripts `adapter: "fixture"`. Owner messages move from `queued` to `delivering` to `delivered` or `failed` (with `error`). While the coordinator is unreachable a message stays `queued` with the reason in `error` and is retried; after 30 minutes, or two hours without a reply, it fails. A reply has `replyTo` set to the message that asked and always stays in that thread, even after `/new`.

| Route | Body | Result |
| --- | --- | --- |
| `POST /api/conversations/{threadId}/messages` | `{"idempotencyKey":"k","text":"…"}` | `{"messageId":"m","thread":{…}}`. Only queues the message; no network call happens in the request. `409 archived_thread`, `409 coordinator_unavailable` when no adapter is configured, `400 invalid_input` for blank text or more than 20,000 characters |
| `POST /api/conversations/new` | `{"idempotencyKey":"k","expectedPrimaryId":"t1","autoApprove":false}` | `{"primaryId":"t2","archivedId":"t1","thread":{…}}`. Archives the primary thread (titled after its first message) and opens a new one with a fresh provider session. Invokes no model. `409 stale_primary` with `currentPrimaryId` |
| `POST /api/conversations/{threadId}/branch` | `{"idempotencyKey":"k","title":"…","sourceMessageId":"m","autoApprove":false}` | `{"thread":{…}}`. A dedicated thread; its first provider turn receives the source thread's history up to the source message |
| `POST /api/messages/{messageId}/retry` | `{"idempotencyKey":"k"}` | `{"thread":{…}}`. Requeues a failed owner message under a new provider idempotency key. `409 not_failed` |
| `POST /api/conversations/{threadId}/autonomy` | `{"idempotencyKey":"k","autoApprove":true}` | `{"thread":{…}}`. An autonomous thread answers new approval prompts with `once`; switching on also answers the prompts already pending in that thread. `409 archived_thread` |
| `POST /api/conversation-approvals/{approvalId}/decide` | `{"idempotencyKey":"k","choice":"once"}` | `{"thread":{…}}`. `choice` is `once`, `session` or `deny` and must be offered by the prompt. Records the decision as `answering`; the dispatcher relays it. `409 approval_not_pending` once decided or expired, `400 invalid_input` for another choice |

`autoApprove` is optional on `new` and `branch`. All of these use the command receipt rules above: an exact retry replays, a changed body under the same key returns `409 idempotency_conflict`.

The server delivers queued messages one at a time per thread. The Hermes adapter calls `POST /v1/runs` with the thread's provider session as `session_id` and `Idempotency-Key: <messageId>:<generation>`, so a resubmission after a crash returns the original run instead of running twice, then polls `GET /v1/runs/{id}`.

A run in `waiting_for_approval` reports its prompts (`pending_controls`, or `approval` on older Hermes servers). Each becomes an approval on the asking message; Hermes' `always` choice is dropped. A decision is sent with `POST /v1/runs/{id}/approval` and the exact `request_id` and `execution_generation`. A `404` or `409` marks it `expired`; a prompt the run no longer reports, or any prompt left when the run ends, expires too. Tool calls are read from `GET /v1/runs/{id}/events` with `Last-Event-ID`, so each poll replays only newer events; previews are capped at 2,000 characters.

`GET /api/decisions` returns persistent workspace decision requests (`{"decisions":[...]}`), plus fixture decisions when `BS_FIXTURES=demo` is enabled and no persistent decisions exist yet.

## Agent profiles and coordinator identity creation

The owner authors reusable profile definitions and requests new specialist identities from the active coordinator. Only the currently bound coordinator generation (authenticated via its generation-fenced `Authorization: Bearer <token>` credential) may call `POST /api/agents` to mint a new specialist actor and profile identity. Replaced coordinators receive `403 {"error":"forbidden","reason":"coordinator_replaced"}`; owners, leads, and peer specialists receive `403 {"error":"forbidden","reason":"active_coordinator_required"}`. Raw bearer tokens are never persisted in `command_receipt` or event payloads.

- `GET /api/profile-definitions` returns `{"definitions":[...]}`.
- `GET /api/agents` returns `{"coordinator":{...},"definitions":[...],"requests":[...],"agents":[...]}`. Each agent includes its stable `actorId`, `avatar`, `origin` (`managed`, `declarative`, or `fixture`), `temporaryIssueId`, `version`, immutable `versions` array, and assignment `activity` array with pinned `profileVersion`.
- `GET /api/agents/{id}` returns `{"agent":{...}}`.
- `GET /api/agents/{id}/export` returns a declarative `black-shores.profile/v1` JSON document excluding secret values.

| POST path | Example body | Response envelope |
| --- | --- | --- |
| `/api/coordinator/handover` | `{"idempotencyKey":"h1","expectedVersion":0,"name":"Shorekeeper","label":"gen-1"}` | `{"coordinator":{...},"token":"bs_tok_…"}` (owner only; increments coordinator generation and fences previous tokens) |
| `/api/profile-definitions` | `{"idempotencyKey":"pd1","expectedVersion":0,"name":"Backend","role":"Rust engineer","instructions":"…","runtime":"codex","model":"gpt-5-codex","environment":"Web shell","skillRefs":["rust"],"toolRequests":["git"]}` | `{"definition":{...}}` |
| `/api/profile-definitions/{id}/update` | `{"idempotencyKey":"pdu1","expectedVersion":1,"name":"Backend","role":"Senior Rust","instructions":"…","runtime":"codex","model":"gpt-5-codex","environment":"Web shell","skillRefs":["rust"],"toolRequests":["git"]}` | `{"definition":{...}}` (`409 read_only_declarative` for declarative definitions) |
| `/api/profile-definitions/{id}/request-agent` | `{"idempotencyKey":"req1","expectedVersion":1,"name":"Mira","temporaryIssueId":null}` | `{"request":{...}}` (queues `pending` while offline; fulfilled by the active coordinator when online) |
| `/api/agents` | `{"idempotencyKey":"ag1","expectedVersion":0,"requestId":"r1","definitionId":"pd1","name":"Mira"}` | `{"agent":{...},"deduplicated":false}` (active coordinator generation only; deduplicates fulfillment of the same `requestId`) |
| `/api/agents/{id}/update` | `{"idempotencyKey":"au1","expectedVersion":1,"role":"Senior Rust","instructions":"…","runtime":"codex","model":"gpt-5-codex","environment":"Web shell","skillRefs":["rust"],"toolRequests":["git"]}` | `{"agent":{...}}` (appends immutable `profile_version` `v+1`; existing assignments retain their pinned version snapshot; `409 read_only_declarative` for declarative profiles) |
| `/api/agents/{id}/promote` | `{"idempotencyKey":"ap1","expectedVersion":1,"name":"Kaito","saveDefinition":true}` | `{"agent":{...},"definition":{...}}` (converts a temporary specialist into a permanent named profile preserving `id`, `actorId`, `avatar`, and history; `409 not_temporary` if already permanent) |
| `/api/agents/{id}/disable` | `{"idempotencyKey":"ad1","expectedVersion":2}` | `{"agent":{...}}` (`409 already_disabled`) |
| `/api/agents/{id}/enable` | `{"idempotencyKey":"ae1","expectedVersion":3}` | `{"agent":{...}}` (`409 already_enabled`) |

Manual assignment (`POST /api/issues/{id}/assign`) works with any enabled specialist profile even while no coordinator is connected, pins `profile_version_id` and a secret-free `config_snapshot` on `assignment`, and rejects temporary specialists scoped to a different issue with `409 temporary_scope_mismatch`.

## Coordinator connection

Owner only. The API key is accepted on write and never returned. `GET /api/coordinator/connection` and every POST below return `{"connection":{...}}`; saving and testing also return `"check":{"reachable":true,"authorized":true,"detail":"…"}`. The connection document has `source` (`none`, `browser` or `environment`), `editable`, `configDirSet`, `adapter`, `url`, `keyStored`, `name`, `online`, `version`, `mcpUrl` and `access` (`bound`, `actorId`, `generation`, `activeTokens`, `issuedAt`).

| POST path | Body | Result |
| --- | --- | --- |
| `/api/coordinator/connection` | `{"adapter":"hermes","url":"http://127.0.0.1:8642","apiKey":"…"}` or `{"adapter":"none"}` | Saves the address and writes the key to `BS_CONFIG_DIR`; `apiKey` may be omitted to keep the stored key. `none` disconnects and deletes the key. `400 invalid_input`, `400 invalid_api_key` (16–512 characters without whitespace), `400 api_key_required`, `409 coordinator_managed_by_environment`, `409 config_dir_unset` |
| `/api/coordinator/connection/test` | `{}` | Checks reachability and the key. `409 coordinator_unavailable` when none is configured |
| `/api/coordinator/access/revoke` | `{}` | Revokes the active coordinator generation's tokens |

Tokens are issued with `/api/coordinator/handover` below.

## Permissions, event history, inbox, delegation, peer messaging and MCP

Every gated action is evaluated at point of use against the project's active `project_policy` version, actor role, and exact target digest. Accepting a revision never implicitly triggers `push`, `create_pr`, `merge`, `publish`, or `deploy`. Specialists can never escalate into coordinator powers (`create_agent`, `change_lead_roster`).

- `GET /api/events` returns `{"events":[...],"nextCursor":N}` from the immutable, monotonically sequenced `workspace_event` stream (`seq` ascending). Optional query parameters: `afterSeq`, `projectKey`, `issueId`, `kind`, `limit` (1–500, default 100). Private Home chat transcripts are excluded from `workspace_event`.
- `GET /api/coordinator/snapshot` returns a fresh coordinator recovery view (`{"coordinator":{...},"latestEventSeq":N,"projects":[...],"issues":[...],"pendingDecisions":[...],"recentEvents":[...]}`), excluding private Home conversation messages.
- `GET /api/decisions` returns persistent Inbox decision requests (`{"decisions":[...]}`). Optional query parameters: `status` (`pending`, `approved`, `declined`, `revoked`, `expired`, `all`), `projectKey`.
- `GET /api/issues/{id}/messages` returns ordered direct peer messages for that issue (`{"messages":[...]}`), enforcing issue membership and checking `issue_access_revocation`.

| POST path | Example body | Response envelope |
| --- | --- | --- |
| `/api/projects/{key}/policy` | `{"idempotencyKey":"pol1","expectedVersion":1,"rules":{"push":"allow"}}` | `{"project":{...}}` (owner only; creates immutable `project_policy_version` `version + 1` and emits `project.policy_updated`) |
| `/api/actions/request` | `{"idempotencyKey":"act1","projectKey":"WEB","issueId":"i1","scopeId":"s1","action":"push","targetDigest":"sha256:abc","targetSummary":"Push branch","consequence":"Pushes verified commit to origin"}` | `{"outcome":"allowed"\|"denied","reason":"…","action":"push","policyVersion":1,"policyVersionId":"…"}` or `{"outcome":"pending","reason":"…","action":"push","policyVersion":1,"policyVersionId":"…","decision":{...}}` |
| `/api/decisions/{id}/resolve` | `{"idempotencyKey":"res1","expectedVersion":1,"choice":"approve","targetDigest":"sha256:abc","surface":"web","note":"Approved"}` | `{"decision":{...}}` (owner only; resolves once across `web`, `discord`, `mcp`, `api`; duplicate resolve returns `409 already_resolved` with `resolvedSurface`; digest or scope mismatch returns `409 stale_target_digest` / `409 stale_scope`; expired returns `409 decision_expired`) |
| `/api/decisions/{id}/revoke` | `{"idempotencyKey":"rev1","expectedVersion":2,"reason":"Hold release"}` | `{"decision":{...}}` (owner only; revokes a pending or approved decision before execution) |
| `/api/actions/execute` | `{"idempotencyKey":"exec1","projectKey":"WEB","issueId":"i1","scopeId":"s1","action":"push","targetDigest":"sha256:abc","decisionId":"d1"}` | `{"execution":{...}}` (re-evaluates active policy and pinned decision at execution time; rejects revoked (`403 decision_revoked`), policy tightened to deny (`403 policy_revoked`), expired (`409 decision_expired`), unapproved (`409 decision_not_approved`), digest mismatch (`409 stale_target_digest`), or scope mismatch (`409 stale_scope`)) |
| `/api/events/ack` | `{"consumerId":"coordinator","cursor":42}` | `{"consumerId":"coordinator","cursor":42}` (monotonic durable consumer replay cursor) |
| `/api/assignments/{id}/roster` | `{"idempotencyKey":"ros1","expectedRosterVersion":0,"memberProfileIds":["p1","p2"]}` | `{"assignmentId":"a1","rosterVersion":1,"memberProfileIds":["p1","p2"]}` (owner or active coordinator only; sets approved specialist roster for a lead assignment) |
| `/api/assignments/{id}/delegate` | `{"idempotencyKey":"del1","targetProfileId":"p1","instructions":"Verify migration","dispatchNow":false}` | `{"assignment":{...}}` (requires lead assignment with at least 2 active roster members — `409 roster_threshold_unmet` otherwise — and target profile on the approved roster) |
| `/api/assignments/{id}/dispatch` | `{"idempotencyKey":"dsp1"}` | `{"assignment":{...}}` (rechecks lead roster membership and authority immediately before dispatch; fails with `403 forbidden` if the specialist was removed from the roster) |
| `/api/issues/{id}/messages` | `{"idempotencyKey":"msg1","recipientActorId":"agent_b","body":"API schema ready"}` | `{"message":{...}}` (ACL-checked peer messaging between active participants on the same issue or parent/child; checks `message_specialist` policy and `issue_access_revocation`; carries zero implicit authority and cannot approve or dispatch work) |
| `/api/issues/{id}/access/revoke` | `{"idempotencyKey":"acc1","actorId":"agent_b"}` | `{"issueId":"i1","actorId":"agent_b","revoked":true}` (immediately blocks future reads and sends for that actor on the issue) |
| `/api/mcp` | `{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}` | Authenticated MCP JSON-RPC 2.0 bridge (`initialize`, `ping`, `tools/list` with an `inputSchema` per tool, `tools/call`; notifications return `202` with no body) reusing the server's domain, authority, and idempotency layer. Actor identity is always derived from the authenticated session or bearer token; any untrusted `actor`, `actorId`, or `role` hints in tool arguments are rejected or stripped. |

## Knowledge vault, learnings and reviewed skills (PC-10)

The vault is the Markdown directory named by `BS_VAULT_DIR`; files on disk stay authoritative and ordinary editors may change them. Without it every vault route returns `503 vault_unavailable`, which is distinct from a search with zero matches. `projects/<KEY>/…` belongs to a project, `shared/…` is visible to every authorized agent and everything else (for example `private/…`) is owner-only. The owner sees the whole vault, or one project plus `shared/` with `projectKey`. A specialist must pass `issueId` for an issue it can currently access and sees that issue's project plus `shared/`; the active coordinator passes `projectKey`. Listings, counts, backlinks, attachments and search are computed from that view only; paths outside it return `404 not_found`, exactly like missing files. Symbolic links, hard-linked files, hidden names and `..` are never followed (`400 invalid_path`, or `409 unsafe_path` on write). Vault events carry no paths or content.

| Route | Body or query | Result |
| --- | --- | --- |
| `GET /api/knowledge/tree` | `?projectKey=` or `?issueId=` | `{"scope","roots","files":[{"path","kind":"note"\|"attachment","size","digest"}]}` |
| `GET /api/knowledge/note` | `?path=…` plus scope | `{"path","digest","content","links":[{"line","path"\|null}],"backlinks":[{"path","line"}],"revisions"}`; records an external edit with an unknown author when the file changed on disk |
| `POST /api/knowledge/search` | `{"terms":["green check"],"projectKey":"WEB","limit":20}` | Case-insensitive fixed-string match: `{"status":"matched"\|"no_match"\|"partial","results":[{"path","line","heading","excerpt","term","digest"}],"searchedFiles","matchedFiles","truncated","unreadable"}`; current project first |
| `POST /api/knowledge/write` | `{"idempotencyKey","path","expectedDigest":null\|"sha256:…","content","sourceRef"?, scope}` | `{"status":"saved"\|"unchanged","note":{"path","digest","link"},"revision"}`; `409 digest_conflict` keeps the rejected text and returns `currentContent` and `proposedContent`; agents get `403 read_only_path` or `{"status":"review_required","proposal"}` according to path rules (project areas default to write, others to review). A replay returns the original result |
| `GET /api/knowledge/history` · `GET /api/knowledge/revisions/{id}` | `?path=…` plus scope | Attributed snapshots (`origin` `owner`, `agent`, `external`, `restore`, `review`) |
| `POST /api/knowledge/restore` | `{"idempotencyKey","revisionId","expectedDigest"}` | Owner rollback as a new revision |
| `GET /api/knowledge/raw` | `?path=…` plus scope | Attachment bytes, `content-disposition: attachment`, sandboxed |
| `GET`/`POST /api/knowledge/policies` | `{"pathPrefix":"projects/WEB/policies","mode":"read_only"\|"review"\|"write"}` | Owner path rules for agent writes |
| `GET /api/knowledge/proposals` · `POST /api/knowledge/proposals/{id}/decide` | `{"verdict":"approve"\|"reject","expectedDigest"}` | Owner review of agent edits; approval writes only while the base digest still matches (`409 base_changed`, `409 stale_proposal`) |
| `POST /api/clarifications` | `{"issueId","questionKey","question","checkedRefs":[{"path","line","digest"?}]}` | `{"clarification","created"}`; one item per issue and key across retries. Checked sources are re-read under the asker's view and marked `stale` when the digest changed |
| `GET /api/clarifications` · `GET /api/clarifications/{id}` | `?state=open\|answered` | Owner and coordinator see all; specialists only accessible issues |
| `POST /api/clarifications/{id}/answer` | `{"idempotencyKey","expectedVersion","answer"}` | Owner only; emits `clarification.answered` (`409 stale_version`) |

Learnings are private to their specialist and the owner and never reach the event stream.

| Route | Body or query | Result |
| --- | --- | --- |
| `POST /api/learnings` | `{"feedbackRef":"message:<id>"\|"review:<id>","trigger","avoid","preferredAction","scope":"source"\|"all"}` | Specialist only. Active immediately, no approval. The feedback must be the owner's and reachable by the specialist (`404 feedback_not_found`). Replaying the same feedback returns the existing entry in its current state with `created: false` |
| `GET /api/learnings?specialist=<actorId>` · `GET /api/learnings/{id}` | | Owner or that specialist; anyone else `404` |
| `POST /api/learnings/{id}/update` | `{"expectedVersion","preferredAction"?,"trigger"?,"avoid"?,"state"?}` | Owner edit (new immutable version), disable, enable or retire |
| `POST /api/experience` · `POST /api/experience/search` | `{"idempotencyKey","issueId","outcome":"attempted"\|"verified","summary","evidenceRef"}` · `{"issueId","terms"?}` | Solution notes shared across authors within the issue's project, verified first |
| `POST /api/context` · `GET /api/context/{id}` | `{"issueId","taskTrigger","budgetChars"?}` | Specialist only. Selects its active applicable learnings within the budget and the approved skills bound to the project or globally; pins `learningVersionIds` and `skillVersionIds` in an immutable manifest readable by that specialist and the owner |
| `POST /api/skills/drafts` | `{"key","trigger","instructions","evidenceRefs":[…],"scope":"project"\|"global"}` | Specialist only. `covered` when an active skill matches the key or trigger, `existing` for the open draft of that key or trigger, `suppressed` after a dismissal of the same evidence, `drafted` otherwise; a new draft needs two distinct owner corrections (`409 insufficient_evidence`) |
| `GET /api/skills/drafts` · `POST /api/skills/drafts/{id}/revise` · `POST /api/skills/drafts/{id}/review` | `{"expectedDigest","trigger","instructions"}` · `{"expectedDigest","verdict":"approve"\|"dismiss"}` | Owner only. Approval applies to the displayed digest (`409 stale_draft`) and current binding (`409 stale_base`), publishes an immutable skill version and moves only that key's binding |

## Forge accounts, redacted credentials and trusted broker

See [forge setup templates](forge-setup.md), [ADR-0018](adr/0018-forge-identity.md) and [F1–F2](specs/delivery.md). Management routes are owner-only. Secret values are never stored in PostgreSQL or returned by the API; raw secret literals are rejected with `409 secret_literal_rejected`. Real broker execution remains blocked (`409 external_setup_blocked`) unless verified under an explicit broker adapter (`BS_FORGE_BROKER=fake` is allowed only with `BS_AUTH_MODE=local_test_stub` for offline synthetic conformance). Missing, unverified, unexpected, expired, or revoked bindings fail closed with zero fallback.

- `GET /api/forge/accounts` returns `{"accounts":[...]}` with explicit forge host, account kind (`dedicated_automation` or `existing_personal`), `expectedAccountId`, login, and explicit Git author/committer name and email.
- `GET /api/forge/bindings` returns `{"bindings":[...]}` with strictly redacted metadata (`secretRefKind`, `secretRef`, `bindingRole`, `integrationMode`, `allowedHost`, `expectedAccountId`, `permittedRepositories`, `capabilities`, `status`, `setupBlocked`, `setupBlockedReason`, verification/rotation/last-use/revocation metadata).
- `GET /api/projects/{key}/forge-settings` returns `{"settings":{...}}` showing the selected forge account, Git identity, separate `forgeBinding` and `gitBinding`, opt-in `assignmentIntakeEnabled` (defaults to `false`), `mentionIntakeEnabled`, `setupMode`, `callbackVerified`, and `setupBlocked` state.
- `GET /api/forge/setup-template?provider=github|gitlab&mode=gh_cli|github_app|glab_cli|gitlab_token[&projectKey=KEY]` returns `{"template":{...}}` enumerating required minimum permissions, webhook callback verification, secret references, owner checklist, and placeholder template text without invented IDs or hosts.
- `GET /api/forge/broker/audit` returns `{"entries":[...]}` from the immutable, secret-redacted `broker_audit_log`.

| POST path | Example body | Response envelope |
| --- | --- | --- |
| `/api/forge/accounts` | `{"idempotencyKey":"fa1","expectedVersion":0,"provider":"github","host":"github.example.test","accountKind":"dedicated_automation","expectedAccountId":"acct-1","accountLogin":"bot","gitAuthorName":"Bot","gitAuthorEmail":"bot@example.test","gitCommitterName":"Bot","gitCommitterEmail":"bot@example.test"}` | `{"account":{...}}` (`409 duplicate_forge_account`) |
| `/api/forge/accounts/{id}/update` | `{"idempotencyKey":"fau1","expectedVersion":1,"accountKind":"existing_personal","accountLogin":"owner-bot","gitAuthorName":"Owner Bot","gitAuthorEmail":"bot@example.test","gitCommitterName":"Owner Bot","gitCommitterEmail":"bot@example.test"}` | `{"account":{...}}` |
| `/api/forge/bindings` | `{"idempotencyKey":"fb1","expectedVersion":0,"accountId":"fa1","label":"GitHub CLI","bindingRole":"forge_cli","integrationMode":"gh_cli","allowedHost":"github.example.test","secretRefKind":"agenix_file","secretRef":"ref://agenix/forge/github-bot-token","permittedRepositories":["acme/atlas"],"capabilities":["read_issue","create_pr"]}` | `{"binding":{...}}` (starts `unverified` and `setupBlocked: true`; `409 secret_literal_rejected` on raw tokens/keys) |
| `/api/forge/bindings/{id}/verify` | `{"idempotencyKey":"fbv1","expectedVersion":1}` | `{"binding":{...},"verification":{...}}` (`409 external_setup_blocked`, `409 account_mismatch`, `409 binding_expired`, `409 binding_revoked`, `409 binding_missing`) |
| `/api/forge/bindings/{id}/rotate` | `{"idempotencyKey":"fbr1","expectedVersion":2,"secretRef":"ref://agenix/forge/github-bot-token-v2"}` | `{"binding":{...}}` (increments `rotationCount` and resets status to `unverified` until re-verified) |
| `/api/forge/bindings/{id}/revoke` | `{"idempotencyKey":"fbk1","expectedVersion":3,"reason":"Rotated off"}` | `{"binding":{...}}` (immediately blocks future and queued broker executions) |
| `/api/projects/{key}/forge-settings` | `{"idempotencyKey":"pfs1","expectedVersion":0,"accountId":"fa1","forgeBindingId":"fb1","gitBindingId":"gb1","repositoryPath":"acme/atlas","setupMode":"gh_cli","assignmentIntakeEnabled":false,"mentionIntakeEnabled":false,"webhookSecretRef":null,"callbackVerified":false}` | `{"settings":{...}}` (`409 archived_project`, `409 stale_version`) |
| `/api/forge/broker/execute` | `{"idempotencyKey":"bx1","projectKey":"WEB","decisionId":"d1","bindingId":"fb1","operation":"open_pr","targetHost":"github.example.test","targetRepo":"acme/atlas","targetDigest":"sha256:abc","title":"Improve dashboard","headBranch":"feat/dash","baseBranch":"main"}` | `{"execution":{...}}` (typed operations only: `open_pr`, `git_push`, `comment_pr`; enforces project policy/decision, isolated `gh`/`glab`/`git` env scrubbing, separate `git_ssh`/`git_https` binding for `git_push`, live account verification, no fallback, and uncertain-outcome reconciliation via `502 provider_outcome_uncertain`) |

## Leased workers (PC-07)

Assigning any profile other than the fixture profile queues a run with a pinned manifest: the profile version snapshot (no secret values), each selected skill by exact version and digest with its `global` or `project` origin, unresolved skill keys, runtime and environment requirements, the scope and policy versions with digests, and the base revision. The database rejects any later change to a run's manifest. A registered worker authenticates with its own bearer token, claims an eligible run and holds a lease fenced by `epoch`. Every worker write must carry the current epoch of a live lease; otherwise it fails with `409 stale_epoch` and the current `state`, which tells the worker to stop its whole task process group. A lease that is not renewed within 30 seconds is marked `lost`, its epoch advances and the issue is blocked; uploaded outputs are retained. A successful exit submits revisions for review and never accepts them.

Only the deterministic fake adapter (`adapterOrigin: "fake"`, runtime `fake`) over trusted synthetic fixtures can execute. Real adapters register but every claim returns `isolation_unverified` until the [isolation trial](specs/environments.md#remaining-e7e9-gates) selects a sandbox backend.

A queued run waits with one of these reasons, checked in this order: `archived_project`, `policy_denied` or `approval_required` (`run_authorized`), `issue_not_ready`, `stale_scope` (the run is cancelled at the next claim), `dependencies_open`, `missing_skill`, then per worker `missing_capability` (runtime and environment), `local_only` (profile `costConstraints.localOnly` with only cloud inference), `cloud_not_authorized` (cloud inference without `new_provider: allow`), `budget_required` (direct API billing without `api_spend: allow` and a positive `costConstraints.budgetCents`), `isolation_unverified`, `wake_required` (only an offline desktop matches; nothing wakes it) or `worker_offline`, and `at_capacity`. An eligible, available always-on worker is preferred over a desktop: a desktop's claim returns `always_on_preferred` while one can take the run.

A worker token authorizes only `/api/worker/claim` and `/api/worker/runs/{id}/…` for runs it leased. Every other route, including reads, actions, events and MCP, returns `403` with `"reason":"worker_scope"`.

- `GET /api/workers` returns `{"workers":[...]}` with each worker's origin, capabilities, `busy` count and `lastSeenAt`.

| POST path | Caller | Example body | Result |
| --- | --- | --- | --- |
| `/api/workers` | Owner | `{"idempotencyKey":"w1","name":"fixture-host","adapterOrigin":"fake","runtimes":["fake"],"environments":["scratch"],"capacity":1,"hostKind":"always_on","inference":"local","billing":"none"}` | `{"worker":{...},"token":"bs_tok_…"}`. The token appears once; a replay returns `"token":null`. A fake origin serves only `fake`, a real one never does (`400 invalid_input`). `409 worker_name_taken` |
| `/api/workers/{id}/disable` | Owner | `{"idempotencyKey":"wd1"}` | `{"worker":{...},"lostRuns":1}`. Rejects the token at once and marks its live leases `lost` |
| `/api/worker/claim` | Worker | `{"idempotencyKey":"c1"}` | `{"lease":{"runId","issueId","epoch","expiresAt","adapterOrigin","manifest","manifestDigest"}}` or `{"lease":null,"reason":"…"}`. Moves the issue to In progress |
| `/api/worker/runs/{id}/heartbeat` | Worker | `{"epoch":1,"message":"Comparing prices"}` | `{"expiresAt":…,"stopRequested":false}` |
| `/api/worker/runs/{id}/events` | Worker | `{"epoch":1,"seq":1,"kind":"progress","message":"Read fixture"}` | `{"deduplicated":false}`. `kind` is `progress`, `tool`, `log` or `usage`; messages are untrusted text of at most 2,000 characters. The epoch is checked before deduplication, so even an exact resend after a stop returns `409 stale_epoch`. A different `kind` or message under an existing `seq` returns `409 event_conflict` |
| `/api/worker/runs/{id}/outputs` | Worker | `{"epoch":1,"name":"report.md","mediaType":"text/markdown","content":"# Report"}` | `{"output":{"name","digest"},"deduplicated":false}`. Only `index.html` and `report.md` until general outputs land; `409 output_conflict` for different bytes under the same name |
| `/api/worker/runs/{id}/complete` | Worker | `{"epoch":1,"exitCode":0,"summary":"Cheapest first"}` | `{"run":{...},"revisionIds":[...]}`. A non-zero exit or no output fails the run and blocks the issue. A replay returns the same result |
| `/api/runs/{id}/stop` | Owner or active coordinator | `{"idempotencyKey":"s1"}` | `{"run":{"state":"stopped"}}`. Advances the epoch; the issue returns to Todo |
| `/api/runs/{id}/retry` | Owner or active coordinator | `{"idempotencyKey":"r1"}` | `{"run":{...}}`, a new queued attempt with the same manifest and `previousRunId`. `409 reconcile_required` only while a lost run holds unpublished outputs (a failed or stopped run's outputs are never published and never block a retry), `409 archived_project`, `409 stale_scope`, `409 retry_limit_exhausted` after `delegationLimits.maxAttempts` (default 3) with a `run.retry_exhausted` event |
| `/api/runs/{id}/reconcile` | Owner or active coordinator | `{"idempotencyKey":"rc1"}` | `{"run":{...},"revisionIds":[...]}`. Publishes a lost run's retained outputs once and moves the issue to In review. `409 nothing_to_reconcile`, `409 archived_project`, or `409 stale_scope` when the issue's scope changed after the run was queued |

### Worker process

`apps/worker` builds `black-shores-worker`, an outbound process that uses only the endpoints above; the shared request and response types live in `crates/protocol`. It claims one run at a time, writes the pinned manifest into a private scratch directory (mode 0700) and starts the task in its own process group. It renews the lease every 10 seconds. A `stale_epoch` or other refusal stops the whole group (SIGTERM, then SIGKILL) and nothing more is written. A server that stays unreachable for 20 seconds, short of the 30-second lease, stops the group locally and leaves the run to be reaped as `lost`. After a zero exit the worker uploads `index.html` or `report.md` only when it is a regular file of at most 1 MiB of UTF-8, then reports the exit code; a non-zero exit uploads nothing. If the lease is fenced while the task exits, the worker writes nothing more. A run the worker refuses after claiming (for example when scratch space cannot be created) is reported at once as exit code 126 with a `log` event, instead of being left to expire. Writes whose outcome is unknown are resent unchanged, and the server deduplicates them. SIGTERM or SIGINT stops a running task group and leaves its lease to expire. A crashed worker's direct task dies with it. On restart the worker stops any leftover task whose working directory is inside one of its `run-*` scratch directories and removes them. Each state directory belongs to exactly one worker process, enforced by a lock; a second worker on the same directory exits with code 2. Task process groups are only signalled with a valid group id, never the worker's own.

Configure it through the environment: `BS_WORKER_SERVER`, `BS_WORKER_TOKEN_FILE` (not readable by group or others), `BS_WORKER_STATE_DIR`, `BS_WORKER_SCENARIO` (`report`, `app`, `silent`, `hang` or `fail-N`), `BS_WORKER_POLL_SECONDS` and `BS_WORKER_ONCE=1`. This build has no TLS client, so it accepts only `http://` to a loopback host. The only runtime that executes is `fake`, whose fixed fixture scripts never include manifest text. `BS_WORKER_RUNTIME=cli` selects a real provider CLI adapter, which exits with code 3 and `isolation_unverified` before claiming. The server would refuse the claim too. Revision files written by a worker are stored but not served from the control-plane origin; previewing them waits for the separate-origin preview gateway.
