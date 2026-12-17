# ADR-0022 · Relay coordinator approvals and allow autonomous threads

Status: Accepted

## Context

The coordinator pauses a run when a command needs a human decision. Black Shores treated the paused run as still working, so the prompt was never shown. The coordinator then denied the command when its own approval timeout elapsed. The owner wants to answer these prompts in the conversation, see which tools the coordinator used, and let a conversation proceed without prompts. Hermes Agent has no per-session bypass on its HTTP API. Its bypasses apply to a whole process or profile.

## Decision

Show each approval prompt on the owner message whose run asked. Offer Allow once, Allow for this session and Deny. Do not offer the provider's permanent allow choice, because it changes the coordinator's allowlist beyond the conversation. Store a decision with the usual command receipt, then let the dispatcher send it to the exact run, prompt and execution generation that asked. A prompt the coordinator stopped waiting for expires and cannot be answered.

A thread can be autonomous. Black Shores then answers each new prompt in that thread with *once* and shows that it answered automatically. Switching autonomy on also answers the prompts already waiting in that thread. The coordinator's hard safety blocks and deny rules still apply. Black Shores never changes the coordinator's own approval settings.

Record tool calls as untrusted display text with the run that produced them.

## Consequences

Autonomy works with any adapter that reports prompts and stays inside Black Shores' authorization path. Autonomous approvals are only as quick as the dispatcher's polling. Prompts appear in the conversation only; listing them in the [inbox](../specs/home.md#h3--right-hand-inbox) remains [open](../questions.md). Tool previews come from the provider and may be truncated or redacted there. See [H5](../specs/home.md#h5--coordinator-approvals-and-activity).
