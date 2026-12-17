# Board and intake

## B1 · Plan work

The project switcher opens a Linear-style board with keyboard navigation, quick create, text search and filters for epic, assignee, priority and status. A card shows its project key, title, priority, assignee, current state, child progress and any pending decision. Open a side panel to review, comment or request a revision without losing board position. Expand to a full workspace when needed.

An issue requires a project and title. Description, acceptance criteria, priority, assignee, epic, dependencies and repository links can follow. An epic groups top-level issues. A subissue inherits its parent's project and epic, can have its own agent and deliverables, and cannot have children. No cycles in dependencies. Internal calls for advice remain in execution history.

The owner controls priority. A coordinator can suggest a different priority. A newly proposed improvement starts in Backlog and cannot run until authorized. Editing material requirements after approval creates a new scope version.

### Inline subissues

A parent with children always shows an expansion control and a completed/total count on the board card. Start collapsed. Clicking the control or activating it by keyboard reveals subissues directly beneath the parent **without opening the parent issue**. Expose expanded state to assistive technology. Each row shows its own key, title, status, assignee and pending decision. Select a row to review that child directly. Closing review restores board position and expansion.

The parent stays in its own status column. A blocked child under an in-progress parent displays its own Blocked status inline. Avoid duplicate standalone cards in this grouped view. When a filter matches only children, include their parent for context and reveal those matches automatically. Distinguish the matching count from overall progress. Restore the user's prior expansion choices when the filter clears.

## B2 · Track status

Drag a top-level card within a column to change its position or across columns to take the indicated action. Show the insertion point and consequence before drop. Offer the same actions through a keyboard and touch menu. A card with an active run stays locked in place and remains openable. Recheck the run and scope at drop time. In the local prototype, In progress indicates a live simulated run. Moving a grouped card keeps its subissues attached and preserves their individual states.

Animate reordering and inline expansion briefly. Respect reduced motion. The owner can move an idle Todo card back to Backlog to withdraw it from the queue.

Proposed board transitions follow this table. The UI explains rejected transitions and offers the missing action. Dragging a card cannot skip an approval.

| From | Action | To |
| --- | --- | --- |
| Backlog | Authorize scope and queue work | Todo |
| Todo | Withdraw from queue | Backlog |
| Todo | Start an eligible assignment | In progress |
| Todo or In progress | Record a blocking dependency, failure or decision | Blocked |
| Blocked | Resolve blocker and recheck eligibility | Todo or In progress if a live run resumes |
| In progress | Submit a reviewable result | In review |
| In review | Request changes on a revision | Todo |
| In review | Explicitly complete after required checks | Done |
| Any open state | Cancel pending work and request active runs stop | Cancelled |
| Done or Cancelled | Reopen with history | Backlog |

Accepting a revision leaves the card in review. Child completion updates progress without closing the parent. A retry or escalation has its own run history. Track the reason for a block separately from status. Preserve board order within columns.

## B3 · Selective forge integration

Connect a GitHub or GitLab repository to one default intake project and select the [forge account](delivery.md) by stable ID. A verified assignment to that account imports the issue when assignment intake is enabled. Keep intake opt-in for a personal account. An authorized mention may trigger intake if enabled. Unrelated issues remain outside Black Shores. Manual import is explicit. Check delivery authenticity and the actor's project authority before scheduling work.

Use forge instance, repository identity and external issue identity to locate an existing link. Deduplicate deliveries and reconcile delayed events against current upstream state. Avoid reflecting a platform-authored update back as a new command. Surface sync errors on the card with retry.

Proposed field ownership for the first adapter:

- Upstream supplies title, description and public discussion. Preserve local criteria and flag material upstream edits for review.
- Black Shores owns planning, scope, assignments, execution, private notes and approval history. Only deliberately public updates and PR links go back.
- External closure or removal of the agent assignment pauses new dispatch for review. Keep history and ask what to do with active work. Internal completion may close the linked issue only under a configured rule.

## B4 · Inbox

Open the [right-hand inbox](home.md#h3--right-hand-inbox) with thread and iteration context. Show pending requests across projects, including scope proposals, clarifications, failures, review requests and external actions. Each links to its source and includes the consequence of each action. An optional Discord thread and the web inbox reference the same decision. Resolve it once and show the result in both.

## Acceptance

- Create an epic, issue and two children. Refuse a grandchild, a cross-project parent and a circular dependency. Reordering does not change scope.
- With an in-progress parent, one completed child and one blocked child, see 1/2 on the card. Expand by keyboard, inspect both statuses and open the blocked child without visiting parent details. Return to the still-expanded card.
- Filter by the blocked child's assignee. The matching row is visible even if the parent was collapsed and assigned to someone else. Clear the filter to restore the prior view.
- Reorder two idle cards and reload. The order persists. Start a queued card and confirm it locks immediately. Stop the run and confirm the card can move again.
- Drop an unreviewed output on Done. The issue stays in review with an explanation. After accepting the current revision, an explicit drop on Done completes it if no gates remain.
- Deliver an assignment twice and a delayed edit once. One card exists. An unrelated issue and an unauthorized mention start no work.
- Approve a proposal on the web, then click a stale Discord button. There is one decision and at most one scheduled assignment for that request.
