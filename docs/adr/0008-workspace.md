# ADR-0008 · Start with one implicit workspace

Status: Proposed

## Context

The owner wants to see work across personal, university and development projects together. Switching contexts to organize those projects would fragment the inbox and artifact feed. A future shared installation could need separate access rules. Organizations are out of scope.

## Decision

Create one workspace automatically with the first owner. Use its ID internally to scope shared resources. Open directly to the owner's projects. Omit workspace setup, switching and management screens. Keep project policies independent and use project filters for everyday navigation. Global skills, inbox and artifacts span the owner's authorized projects.

Consider a second workspace only when a distinct set of people needs access to a distinct set of resources. If that need arises, use the workspace itself as the ownership boundary. Do not introduce an organization above it.

## Consequences

The initial UI has no extra navigation level. Workspace-aware keys preserve a place to attach future membership rules, but do not by themselves enforce isolation. Before allowing multiple workspaces, design identity membership, authorization, credential and worker isolation, cross-workspace visibility and migration tests. Defer that work until a real sharing requirement exists.
