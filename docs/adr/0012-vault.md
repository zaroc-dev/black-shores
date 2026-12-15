# ADR-0012 · Search shared Markdown by keyword

Status: Accepted

## Context

The owner and agents need to maintain knowledge together, inspect the source of an answer and work with familiar file tools.

## Decision

Use an interconnected Markdown vault with tags, keywords and attachments. Inspect the current project first. When context is missing, search authorized notes with ripgrep or an equivalent text tool. Ask the owner through the inbox if the question remains unresolved. Omit semantic retrieval, embeddings and a separate RAG service.

## Maintenance

Agents can maintain authorized notes automatically using dedicated skills. The owner can also request a vault update directly. See [K4](../specs/knowledge.md#k4--maintain-the-vault).

## Consequences

The vault must be useful directly on disk. Authors can add the words people actually search for without changing the note title. Access checks must precede search. See the [proposed file convention and examples](../specs/knowledge.md).
