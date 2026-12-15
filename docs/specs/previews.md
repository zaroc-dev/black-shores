# Application previews

## R4 · Review lifetime

From the board, open the integrated application at the exact revision submitted for review. Offer refresh, open separately and version selection. Show starting, ready, stopped, failed or unavailable with a reason and the relevant recovery action.

| Event | Behavior |
| --- | --- |
| Revision enters review | Start its services, wait for readiness and expose the authenticated route |
| Agent exits, browser closes or reviewer is idle | Keep the preview running while review remains open |
| Review ends | Revoke the route and stop the app and its private services. Preserve screenshots, feedback and relaunch inputs |
| Owner selects an earlier revision | Offer **Start this version**. Use that revision's inputs and a fresh route without replacing the active preview |
| Recheck ends | Offer **Stop recheck**. Closing a recheck never stops another review |
| Restart fails or inputs have expired | Explain what is missing and show retained evidence. Never substitute the latest build |

Proposed interpretation: accepting, rejecting, requesting changes, superseding the revision or cancelling the issue ends that revision's review. Closing a browser tab does not. Accepting still leaves issue completion and external actions separate. Reopening for inspection leaves prior verdicts intact.

Give the preview its own worker lease and lifecycle independent of the coding sandbox. Deduplicate starts for the same open review. On worker loss, invalidate stale routes and restore from pinned inputs where possible. Surface capacity problems instead of silently evicting an active review.

## R5 · Compare and comment

The first review surface is the live application. Allow agents to attach before and after screenshots. Label each with revision, route and viewport. Prefer the same route, fixture and viewport for both. Flag mismatches and show a single image when its counterpart is missing. Comparing saved images does not require two running apps.

Support an explicit element selection mode where available. Clicking a target in that mode should anchor feedback without triggering its normal action. Attach the revision, sanitized route, viewport, element description and optional locator or screenshot region. Keep stale anchors on their original revision. Let the owner submit plain comments when selection is unavailable.

Trial an isolated preview frame with a separate-tab fallback first. Test a fuller client-side browser only if it improves navigation or inspection. Never bypass an application's framing policy or share control-plane credentials. Cross-origin element selection requires cooperation from the app or a separately authorized inspection surface. For an opt-in preview helper, validate message origin, sender, payload and session. Treat selection data as untrusted. See [same-origin restrictions](https://developer.mozilla.org/en-US/docs/Web/Security/Defenses/Same-origin_policy) and [postMessage](https://developer.mozilla.org/en-US/docs/Web/API/Window/postMessage).

Later experiments include drawing annotations, opt-in console and network error capture and recording reproduction steps. Require deliberate capture and allow inspection and redaction before attaching evidence. Avoid recording credentials, request bodies and unrelated browsing.

## R6 · Supporting services trial

Use the [project's existing start command](../adr/0017-preview-services.md). Start each retained revision in an isolated runtime with its own ports, process manager, database, cache and mail sink where applicable. Allow access only to the intended web endpoint. Use synthetic fixtures and block real mail or production integrations. Stop dependent processes even after partial startup failure.

Proposed restart default: rebuild from the pinned revision and environment with fresh seed data. Label the reset. Exact restoration of prior user interactions requires an explicit data snapshot policy.

## Acceptance

- Close the browser and end the coding run. Return to a working v1 preview. Request changes and verify that v1 and its dependencies stop.
- Restart v1 while v2 is under review. Verify both application versions and isolated test data. Stop v1 without interrupting v2. Accept v2 and verify teardown while the issue stays open.
- Compare saved images with both services stopped. Attach a comment to a v1 element and verify it never silently moves to v2. Repeat against a page that refuses framing and verify the separate-tab fallback.
- Exercise a flake using devenv, a standalone devenv project and a plain start script. Confirm no duplicate service configuration, no cross-revision process attachment and complete cleanup on startup failure.
