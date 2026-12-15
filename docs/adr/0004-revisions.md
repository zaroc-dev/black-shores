# ADR-0004 · Review immutable revisions independently

Status: Accepted

## Context

The owner reviews outcomes from the board and global feed. A preview may change while a review is open.

## Decision

Bind feedback and acceptance to immutable artifact revisions. Completion is an explicit issue operation. Merge and publication each require their own policy decision for an exact target.

## Consequences

Retain evidence after workspace cleanup. Keep review state separate from execution and issue state. Test with two revisions and stale tabs.
