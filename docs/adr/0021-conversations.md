# ADR-0021 · Continue one primary conversation until /new

Status: Accepted

## Context

The owner wants to continue talking to Shorekeeper across visits and take focused work into separate threads.

## Decision

Home resumes the owner's primary conversation with the configured coordinator. A standalone `/new` starts a fresh primary conversation. A dedicated thread has its own context and can continue independently. Sending an ordinary message never resets the conversation.

## Consequences

Keep thread identity separate from provider sessions, assignments and iterations. A fresh primary conversation leaves active work and pending decisions intact. See [H4](../specs/home.md#h4--conversation-lifetime) for proposed retention and routing details.
