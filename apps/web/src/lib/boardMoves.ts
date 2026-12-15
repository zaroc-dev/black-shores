import type { Issue, Stage } from './fixtures';
import type { MoveAction } from './dataSource';

export type Move = { action: string; error?: never } | { error: string; action?: never };

export function locked(issue: Issue) {
  return issue.activeRun ?? issue.state === 'In progress';
}

export function apiMoveAction(from: Stage, to: Stage): MoveAction | null {
  if (from === to) return 'reorder';
  if (from === 'Backlog' && to === 'Todo') return 'authorize';
  if (from === 'Todo' && to === 'Backlog') return 'withdraw';
  if (from === 'Todo' && to === 'Blocked') return 'block';
  if (from === 'Blocked' && to === 'Todo') return 'resolve';
  if (to === 'Cancelled' && from !== 'Done' && from !== 'Cancelled') return 'cancel';
  if ((from === 'Done' || from === 'Cancelled') && to === 'Backlog') return 'reopen';
  return null;
}

export function boardMove(
  issue: Issue,
  target: Stage,
  pending: boolean,
  unfinished: boolean,
  allowResolveBlocked = false,
): Move {
  if (locked(issue)) return { error: 'Stop the active run before moving this issue.' };
  if (issue.state === target) return { action: 'Reorder' };
  if (pending) return { error: 'Resolve the pending decision in Inbox first.' };
  switch (target) {
    case 'Backlog':
      if (issue.state === 'In review') return { error: 'Finish the review or request changes first.' };
      return {
        action:
          issue.state === 'Done' || issue.state === 'Cancelled' ? 'Reopen issue' : 'Return to backlog',
      };
    case 'Todo':
      if (issue.state === 'Backlog') return { action: 'Authorize and queue' };
      if (issue.state === 'In review')
        return { error: 'Open the revision to request changes with feedback.' };
      if (issue.state === 'Blocked') {
        if (allowResolveBlocked) return { action: 'Resolve blocker' };
        return { error: 'Resolve the blocker before queueing work.' };
      }
      return { error: 'Reopen the issue in Backlog first.' };
    case 'In progress':
      if (issue.state !== 'Todo') return { error: 'Queue this issue in Todo first.' };
      if (!issue.agent && !issue.assigneeId) return { error: 'Choose an assignee in Overview first.' };
      return { action: 'Start simulated run' };
    case 'In review':
      return { error: 'Submit a result from the running issue to start review.' };
    case 'Done':
      if (issue.state !== 'In review' || issue.revisions.at(-1)?.verdict !== 'Accepted')
        return { error: 'Accept the current revision before completing this issue.' };
      if (unfinished) return { error: 'Complete outstanding subissues first.' };
      return { action: 'Complete issue' };
    case 'Blocked':
      return { error: 'A blocker needs a recorded reason.' };
    case 'Cancelled':
      if (issue.state === 'Done') return { error: 'Reopen the issue in Backlog first.' };
      return { action: 'Cancel issue' };
  }
}
