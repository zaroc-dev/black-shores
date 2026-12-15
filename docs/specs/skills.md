# Skills registry and distribution

## S1 · Manage skills

The Skills view lists stable keys, descriptions, triggers, source, scope, active revision, dependencies and usage. Filter by global, project or specialist scope. Open a skill to edit Markdown, compare revisions, review proposals, inspect dependencies, see which agents and machines use it and roll back to a known revision.

Import individual skill bundles or selected skills from a Git repository. Pin the source commit and content digest. Show changes before advancing a pin. Preserve supporting files within the bundle. Keep declarative sources read-only and offer a patch for upstream edits. Route agent-generated changes through the [skill review workflow](learnings.md#l3--from-repeated-corrections-to-a-skill).

Resolve declared skill and tool dependencies before activation. Show missing requirements, cycles, incompatible pins and scope conflicts. A global skill cannot silently pull in private project material. Importing content never runs scripts or grants permissions. Keep previous working versions available. Track distinct managed runs that loaded each revision and last use. Show unknown usage for standalone tools without telemetry.

## S2 · Use skills from any terminal

Proposed delivery uses a local sync command or service, configurable through Nix or a standalone installation. Enroll a machine and choose its CLI targets once. Synchronize active global skills automatically on changes or reconnect. Cache the last working bundle locally so a new standalone CLI session can discover skills while Black Shores is offline. Neither a running task nor a coordinator session is necessary.

Each adapter translates the bundle into its supported discovery format. Start with Codex and Claude Code. Verify discovery, refresh behavior and compatibility for each adapter before advertising support. Show a clear unsupported status for any CLI or skill that cannot be represented faithfully.

Stage and verify the new bundle, then switch the managed copy atomically. Track installed paths and digests. Preserve unmanaged files and locally modified copies. Report collisions for resolution. A failed upgrade leaves the previous version usable. Retire only unchanged managed copies. Display desired and installed versions, last successful sync, pending changes and errors per target. An offline device may retain an older version until it reconnects.

Only active global bindings enter general CLI discovery. Project and specialist skills remain scoped to eligible assignments. Give the sync client read access only to the published bundles it needs. Never export private learnings, evidence, credentials, drafts or the vault as part of skill distribution.

## Acceptance

- Import a single skill and a pinned Git collection. Detect a missing tool and a dependency cycle. Show a diff before updating a pin.
- Activate a reviewed global skill. Start supported CLIs from unrelated directories on two enrolled hosts. Verify discovery without opening Black Shores. A private specialist skill stays absent.
- Disconnect one host, roll back a version and reconnect. Verify convergence, preserve local edits and avoid counting installation as usage. An active managed run retains its pinned revision.
