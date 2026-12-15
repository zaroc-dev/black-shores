# ADR-0005 · Separate specialists from machines

Status: Accepted

## Context

Work ranges from local extraction to multi-agent software development. Available models and hosts change.

## Decision

Support predefined and temporary specialists, versioned shared skills, interchangeable runtimes and Nix-based environments. Keep worker selection separate. Honor the existing approval requirement to wake the desktop.

## Consequences

Resolve capabilities before dispatch. Pin effective inputs per run. Nix environment provisioning requires a separate isolation mechanism for untrusted workloads.
