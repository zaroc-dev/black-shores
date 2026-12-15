# Slice 1 local API

Axum listens on `http://127.0.0.1:3210` by default. Set `BS_ADDR` to another loopback address, such as `127.0.0.1:0` in tests. Non-loopback addresses are refused. Use same-origin `/api` paths via the development proxy. JSON responses use HTTP 200 on success. IDs are opaque strings. Examples abbreviate IDs. The server derives the local owner from the seeded workspace. Never send an actor. This loopback stub is for development only.

## Board

- `GET /api/projects` returns `{"projects":[{"id":"p","key":"WEB","name":"Atlas","version":1}]}`. Seed keys are WEB and SHOP.
- `GET /api/projects/WEB` returns the project object. Use project keys in paths.
- `GET /api/projects/WEB/board` returns the following shape. Issues are flat, including children. Group by parentId, sort each column by ascending position and compute progress before filtering. The mixed parent has one done and one blocked child.
- `GET /api/issues/{id}` returns one issue object. WEB-1 starts in review with Dashboard v1. SHOP-1 has Shopping report v1.

```json
{
  "project":{"id":"p","key":"WEB","name":"Atlas","version":1},
  "profiles":[{"id":"fake","name":"Demo specialist"}],
  "issues":[{"id":"i","key":"WEB-1","projectKey":"WEB","number":1,"title":"Improve dashboard","description":"","acceptanceCriteria":"","scopeId":"s","status":"in_review","priority":"high","position":1,"parentId":null,"childIds":[],"assignee":{"id":"fake","name":"Demo specialist"},"blockedReason":null,"activeRun":false,"version":3}]
}
```

Assignee is nullable. Status values are backlog, todo, in_progress, blocked, in_review, done, cancelled. Priority values are none, low, medium, high, urgent.

## Commands

POST JSON with a fresh `idempotencyKey` per intent. Retry with the identical body and path to replay the original 200 result even after later edits. All commands return `{"issue":{...}}` with the full issue. Refresh the board after writes. Create uses the project version and increments it. All others use the issue version.

| POST path | Example body |
| --- | --- |
| `/api/projects/WEB/issues` | `{"idempotencyKey":"c1","expectedVersion":1,"title":"Improve layout","description":"","acceptanceCriteria":"","priority":"high","parentId":null}` |
| `/api/issues/{id}/move` | `{"idempotencyKey":"m1","expectedVersion":1,"status":"todo","nextSiblingId":null,"action":"authorize","scopeId":"s"}` |
| `/api/issues/{id}/priority` | `{"idempotencyKey":"p1","expectedVersion":2,"priority":"urgent"}` |
| `/api/issues/{id}/assign` | `{"idempotencyKey":"a1","expectedVersion":2,"profileId":"fake","scopeId":"s"}` |
| `/api/issues/{id}/reviews` | `{"idempotencyKey":"r1","expectedVersion":4,"revisionId":"v1","verdict":"request_changes","feedback":"Narrow the sidebar"}` |
| `/api/issues/{id}/complete` | `{"idempotencyKey":"d1","expectedVersion":7}` |

Create requires only title and the two command fields. Defaults are backlog, none, empty strings and no parent. Move inserts before nextSiblingId (omit or null to append) within the destination status and same parent. Use reorder for same status, authorize for backlog → todo, withdraw for todo → backlog, block with nonempty reason for todo → blocked, resolve for blocked → todo, cancel for open → cancelled and reopen for done/cancelled → backlog. Always pass scopeId on move and assign. Active runs lock moves. Use assign to start from todo or explicitly authorize and start from backlog. Poll issue and run every 500 ms until activeRun clears, then refresh artifacts. Fixture runs take about two seconds.

Review verdicts are feedback (comment only), reject, request_changes and accept. All except accept require nonblank feedback. Pass the exact displayed revisionId. Requesting changes starts a follow-up on that base. Accept leaves status in_review. Complete requires accepted current deliverables and no open children or blockers.

Errors include 400 invalid_input, 403 forbidden, 404 not_found and 409 conflicts. Examples are `{"error":"stale_version","currentVersion":5}`, `{"error":"stale_revision","revisionId":"v1","currentRevisionId":"v2"}`, `{"error":"idempotency_conflict"}`, `{"error":"active_run"}`, `{"error":"stale_scope"}`, `{"error":"invalid_anchor"}`, `{"error":"invalid_transition"}` and `{"error":"completion_blocked"}`. Refresh on conflict and require a new explicit decision.

## Evidence

- `GET /api/issues/{id}/run` returns `{"run":{"id":"r","state":"running","progress":50,"message":"Building fixture"}}` or `{"run":null}`. Progress is 0–100. Terminal state is succeeded.
- `GET /api/artifacts` and `GET /api/issues/{id}/artifacts` return the same envelope, newest head first, revisions oldest first. Kinds are html and markdown. Verdict is null until reviewed. Times are UTC. Use the file URL directly in a sandboxed iframe for HTML or fetch as text for Markdown.
- `GET /api/revisions/{id}` returns the single revision object. `GET /api/revisions/{id}/files/{name}` returns retained trusted bytes for that revision only.

```json
{"artifacts":[{"id":"a","issueId":"i","issueKey":"WEB-1","projectKey":"WEB","name":"Dashboard","kind":"html","currentRevisionId":"v1","revisions":[{"id":"v1","number":1,"previousId":null,"runId":"r","producer":"Demo specialist","createdAt":"2026-01-01T10:00:00Z","summary":"Wide sidebar","verdict":null,"files":[{"name":"index.html","mediaType":"text/html","url":"/api/revisions/v1/files/index.html","digest":"sha256hex"}],"reviews":[{"id":"x","revisionId":"v1","verdict":"feedback","feedback":"Looks good","createdAt":"2026-01-01T10:01:00Z","author":"Owner"}]}]}]}
```

## Home fixtures

- `GET /api/conversations` returns `{"coordinator":{"name":"Shorekeeper","online":false},"primaryId":"primary","threads":[{"id":"primary","kind":"primary","title":"Home","messages":[{"role":"owner","text":"What is pending?"}]}]}`. Dedicated threads have kind dedicated. Roles are owner and coordinator.
- `GET /api/decisions` returns `{"decisions":[{"id":"d1","threadId":"layout","iteration":1,"issueKey":"WEB-1","action":"Review layout","consequence":"Use the compact layout"}]}`. These two endpoints are read-only synthetic context. Use the global feed for recent artifacts.
