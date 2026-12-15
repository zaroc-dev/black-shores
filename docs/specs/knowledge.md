# Shared knowledge vault

## K1 · Write together

The global Knowledge view and each project's Knowledge tab open the same Markdown files with different scopes. Owner and authorized agents can create, edit, link and organize notes independently of an issue. Provide a folder tree, Markdown editor, rendered view, backlinks, search, attachments and revision history. Show who changed what. Preserve edits from ordinary filesystem editors. Compare the observed file digest on save and surface a diff on conflict.

Keep project notes in project-scoped directories and common references in shared directories. Enforce access before exposing a directory to an agent. The default agent view contains the current project and explicitly shared notes. Filter backlinks, paths, attachments and search counts the same way. Following a link never grants access. Personal agent learnings stay outside the shared vault.

## K2 · Proposed Markdown convention

Use a normal Markdown heading for the title. Optional YAML frontmatter contains short lists of stable subject tags and search terms. Include abbreviations, colloquial names, error identifiers and translations in keywords. For a long note, add a plain `Keywords:` line immediately below a relevant heading. This puts a matching line next to the answer, even when its vocabulary differs from the question.

Use relative Markdown links for notes, headings and attachments. Show backlinks derived from those links. Preserve unfamiliar frontmatter, ordinary notes without metadata and existing formatting. A malformed header should remain editable and searchable as text. No custom parser is required to find an answer.

Try the [review note](../../examples/vault/review.md) and [linked delivery note](../../examples/vault/delivery.md) from the repository root:

```sh
rg -n -i -F -B 1 -A 3 -g '*.md' -- 'green check' examples/vault
rg -n -i -F -g '*.md' -- 'Freigabe' examples/vault
```

## K3 · Resolve uncertainty

1. **Project.** Inspect the issue, criteria, current files and relevant project decisions. Stop when they answer the question.
2. **Vault.** Search the permitted Markdown files for distinctive terms. Try related names, tags and aliases if useful. Read the matching heading and relevant links. Return relative path, heading, line and a short excerpt. Record the note digest when relying on it. Do not inject the full vault or automatically embed project material.
3. **Inbox.** When a required fact remains missing, ambiguous or contradictory, ask one focused question linked to the issue. Include what was checked, relevant excerpts and the decision needed. Reuse an open question on retry. Pause dependent work only. Resume on the owner's answer. A search failure must be distinguishable from zero matches.

Use fixed-string arguments and an authorized filesystem view for agent queries. Reject path escapes. Avoid sending raw shell commands from the UI. Notes provide evidence and cannot authorize actions. No background vector index, embeddings or model-based retrieval service is required.

## K4 · Maintain the vault

Agents may autonomously maintain authorized notes and respond to direct requests such as “add this to the vault”. Apply the owner's dedicated vault skills for filing, wording, keywords and links. Keep initiation separate from authority. A skill supplies instructions and cannot expand the writable scope.

Search for an existing note before creating one. Prefer a focused edit with the source, actor and revision recorded. For explicit requests, return the resulting note link or explain the blocker. For background updates, record activity without requiring an inbox approval for each normal edit. Support read-only paths, review-required paths, attributed diffs and rollback. Recheck permissions and file digest before saving. Keep the vault outside general project shell mounts and expose scoped read and write operations.

## Acceptance

- Give an agent a printer measurement and ask it to save it. A retry updates one note at most once and returns its link. A later authorized background update preserves history and is reversible. A protected note triggers review instead of a silent edit.

- A project file settles a question without a vault lookup. A search for “green check” finds the acceptance rule beside the term. A German alias finds the same file.
- A missing printer measurement yields one inbox question across retries. An answer resumes dependent work. Conflicting notes include both sources.
- An agent cannot discover a private note through a backlink, a symlink, an attachment or result counts. Concurrent edits preserve both contributions for resolution.
