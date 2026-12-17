# Home and navigation

## H1 · Start with a conversation

Home opens with a centered composer for the configured coordinator. On the first installation the prompt reads “Ask Shorekeeper anything…”. The owner can ask for a briefing, give instructions or discuss a plan. Never generate a briefing just because Home opened. Preserve manual navigation and show coordinator availability if disconnected.

Keep only two quiet lists below the composer, Recent artifacts and Pending. Start with two rows each. Link to the full feed and inbox. Hide empty sections or use a short empty state. Avoid metrics, automatic reports and a permanent sidebar on first visit. Use shadcn-style controls, restrained ocean-blue highlights and generous space. The butterfly, fine waves, greeting, project selector and attachment control are proposed details in the [interactive concept](../mockups/home.html). It uses local fixtures and simulated actions.

## H2 · Collapsible left navigation

The top-left control toggles navigation. Preserve the active route, current draft and selected context. Use the configured coordinator display name.

| Group | Destinations |
| --- | --- |
| Main | Home, Inbox, Shorekeeper, My Issues, Artifacts |
| Projects | All Projects, pinned projects |
| Intelligence | Agents, Skills, Knowledge, Automations |
| Infrastructure | Workers, Environments, Integrations, Credentials |
| Footer | Settings |

## H3 · Right-hand inbox

The top-right Inbox control and sidebar Inbox entry open the same right-hand drawer over the current view. Pending approvals on ongoing threads and iterations come first. Show the thread title, issue when present, iteration, requested action and consequence. Allow inspection of the original conversation before deciding. Preserve the exact pending request when returning from the thread. A thread can have several requests. Group by thread and identify the relevant iteration on each.

Use the [shared inbox decision](board.md#b4--inbox). Resolve against its original scope and target. A superseded iteration cannot authorize newer work. Handle simultaneous Discord decisions without duplicate actions. Closing with Escape or the close button restores focus, draft and scroll position. On narrow screens the drawer can occupy the available width.

## H4 · Conversation lifetime

Home and the coordinator entry resume the same primary conversation for the owner. Reloading, changing projects, closing a drawer or reconnecting never creates a new chat. Home can stay visually quiet between visits while retaining context. Show recent turns and let the owner open history when continuing.

Offer **Continue in thread** on an exchange. Carry the selected exchange and authorized links into a dedicated conversation. Display its title and a return to the primary conversation. Route subsequent messages and replies to the selected thread. Opening an issue discussion from the inbox goes directly to its dedicated thread. Switching preserves each draft.

Proposed reset behavior:

- Recognize a standalone `/new` from the owner in the primary composer. Treat mentions of the command in prose, quoted material or tool output as text. Never send the reset as a model prompt.
- Archive the previous primary transcript for read-only lookup. Start with a fresh coordinator session and no previous turns or conversation summary. Preserve saved knowledge, project settings, running assignments, dedicated threads and pending approvals.
- Late replies stay with the thread that requested them. Refresh stale clients before accepting a send against an archived primary. In a dedicated thread, offer a return to Home before resetting the primary.
- Keep external channel mappings explicit. Do not copy private Home history into Discord by default.

## H5 · Coordinator approvals and activity

When the coordinator asks before running a command, show the request under the owner message whose run asked. Show the command, the coordinator's reason and the offered choices: Allow once, Allow for this session and Deny. Never offer a choice that changes the coordinator's permanent allowlist. Mark the message as waiting for approval. After a decision, keep the request visible with who decided, the choice and whether the coordinator received it. A request the coordinator stopped waiting for, for example after its own timeout, is marked as expired and cannot be answered. A request in an archived thread can still be answered.

Offer **Ask first** and **Autonomous** in the composer. In an autonomous thread Black Shores answers new requests with *once* and labels them as automatic. Switching autonomy on also answers requests already waiting in that thread. Other threads are unaffected. The coordinator's hard safety blocks still apply. A thread can be created autonomous. [ADR-0022](../adr/0022-coordinator-approvals.md) records the decision.

List the run's tool calls under the message with tool name, input and result previews, duration and failures. Expand the list while a tool is running. Treat these previews and prompt text as untrusted provider output and display them as plain text.

## Acceptance

- Send two messages across a reload and verify the same primary ID. Branch one exchange, reply in the dedicated thread, then return to the original primary with its draft intact.
- Replay one reset request twice. Verify one new primary, no model invocation and no old context. A delayed reply remains with the archived transcript. The dedicated thread and pending approval still work.

- Open Home with no request. No agent run or briefing starts. Send a question and continue in the configured coordinator conversation.
- Open the inbox while composing. Inspect one iteration's thread and return. Close the drawer and recover the original draft and project selection.
- Receive two approvals for different iterations. Resolve one externally and refresh the drawer without disturbing the other. Reject stale actions.
- Send a message whose run asks for approval. See the request and the run's tool calls. Allow it once and receive the reply. Replaying the decision returns the same result, and a second decision conflicts. A request the coordinator stopped waiting for expires.
- Switch a thread to Autonomous. The next request is answered automatically and labeled. A waiting request in another thread stays pending. Autonomy survives a reload and cannot change on an archived thread.
