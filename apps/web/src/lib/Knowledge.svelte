<script lang="ts">
  // PC-10 owner view of the shared Markdown vault: folder tree, literal search with
  // path/line/digest, rendered note, editor with digest-checked saves and conflict diff,
  // filtered backlinks and revision history with rollback.
  import BookOpen from '@lucide/svelte/icons/book-open';
  import Paperclip from '@lucide/svelte/icons/paperclip';
  import ArrowLeft from '@lucide/svelte/icons/arrow-left';
  import Plus from '@lucide/svelte/icons/plus';
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Input } from '#lib/components/ui/input/index.ts';
  import { Label } from '#lib/components/ui/label/index.ts';
  import { Textarea } from '#lib/components/ui/textarea/index.ts';
  import { Badge } from '#lib/components/ui/badge/index.ts';
  import * as Card from '#lib/components/ui/card/index.ts';
  import ListRow from '#lib/components/ListRow.svelte';
  import PageTabs from '#lib/components/PageTabs.svelte';
  import { diffLines, parseInline, parseMarkdown } from './markdown';
  import {
    knowledge,
    KnowledgeError,
    type SearchResult,
    type VaultNote,
    type VaultRevision,
    type VaultTree,
    type WriteConflict,
  } from './knowledgeApi';

  let { projectKey = undefined }: { projectKey?: string } = $props();

  const muted = 'my-2.5 leading-relaxed text-muted-foreground';
  const field = 'grid min-w-0 flex-1 gap-2 text-[13px] text-neutral-300';

  let tree = $state<VaultTree | null>(null);
  let error = $state('');
  let busy = $state(false);
  let query = $state('');
  let found = $state<SearchResult | null>(null);
  let note = $state<VaultNote | null>(null);
  let draft = $state('');
  let tab = $state('Read');
  let history = $state<VaultRevision[]>([]);
  let conflict = $state<WriteConflict | null>(null);
  let creating = $state(false);
  let newPath = $state('');
  let saved = $state('');

  const blocks = $derived(note ? parseMarkdown(note.content) : []);
  const dirty = $derived(!!note && draft !== note.content);

  function fail(e: unknown) {
    error = e instanceof Error ? e.message : 'Request failed.';
  }

  async function load() {
    error = '';
    try {
      tree = await knowledge.tree(projectKey);
    } catch (e) {
      tree = null;
      fail(e);
    }
  }

  $effect(() => {
    void projectKey;
    void load();
  });

  async function open(path: string) {
    busy = true;
    error = '';
    saved = '';
    conflict = null;
    try {
      note = await knowledge.note(path, projectKey);
      draft = note.content;
      tab = 'Read';
      history = [];
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
    }
  }

  async function runSearch(e: SubmitEvent) {
    e.preventDefault();
    const term = query.trim();
    if (!term) return (found = null);
    busy = true;
    error = '';
    try {
      found = await knowledge.search([term], projectKey);
    } catch (err) {
      found = null;
      fail(err);
    } finally {
      busy = false;
    }
  }

  async function save(path: string, expected: string | null, content: string) {
    busy = true;
    error = '';
    saved = '';
    try {
      const res = await knowledge.write(path, expected, content, projectKey);
      conflict = null;
      creating = false;
      await load();
      await open(res.note.path);
      saved = res.status === 'unchanged' ? 'No changes to save.' : 'Saved to the vault.';
    } catch (e) {
      if (e instanceof KnowledgeError && e.body.error === 'digest_conflict') {
        conflict = e.body as unknown as WriteConflict;
      } else fail(e);
    } finally {
      busy = false;
    }
  }

  async function showHistory() {
    if (!note) return;
    try {
      history = (await knowledge.history(note.path, projectKey)).revisions;
    } catch (e) {
      fail(e);
    }
  }

  async function restore(r: VaultRevision) {
    if (!note) return;
    busy = true;
    try {
      await knowledge.restore(r.id, note.digest);
      await open(note.path);
      tab = 'History';
      await showHistory();
      saved = `Restored revision ${r.number}.`;
    } catch (e) {
      fail(e);
    } finally {
      busy = false;
    }
  }

  function originLabel(r: VaultRevision): string {
    if (r.origin === 'external') return 'External editor · unknown author';
    const who = r.actorName ?? r.actorId ?? 'Unknown';
    return `${who} · ${r.origin}${r.sourceRef ? ' · ' + r.sourceRef : ''}`;
  }

  const short = (d: string | null) => (d ? d.replace('sha256:', '').slice(0, 12) : 'none');
</script>

{#snippet inline(text: string)}
  {#each parseInline(text) as run}
    {#if run.kind === 'strong'}<strong>{run.text}</strong>
    {:else if run.kind === 'code'}<code>{run.text}</code>
    {:else}{run.text}{/if}
  {/each}
{/snippet}

<section aria-label="Knowledge vault" class="my-5 grid gap-4">
  {#if error}<p role="alert" class="text-sm text-destructive">{error}</p>{/if}
  {#if note}
    <div class="flex flex-wrap items-center gap-2">
      <Button variant="link" class="px-0" onclick={() => (note = null)}>
        <ArrowLeft />All notes
      </Button>
      <h2 class="text-[17px] font-medium">{note.path}</h2>
      <Badge variant="outline" class="font-mono text-xs" title={note.digest}>
        {short(note.digest)}
      </Badge>
    </div>
    <PageTabs
      items={['Read', 'Edit', 'History']}
      active={tab}
      onselect={(t) => {
        tab = t;
        if (t === 'History') void showHistory();
      }}
    />
    {#if saved}<p role="status" class="text-sm text-success">{saved}</p>{/if}
    {#if tab === 'Read'}
      <article class="grid gap-2 leading-relaxed">
        {#each blocks as b}
          {#if b.type === 'heading'}
            <h3 class={b.level <= 1 ? 'text-[19px]' : 'text-[15px] font-medium'}>
              {@render inline(b.text)}
            </h3>
          {:else if b.type === 'paragraph'}<p>{@render inline(b.text)}</p>
          {:else if b.type === 'list'}<ul class="list-disc pl-5">
              {#each b.items as item}<li>{@render inline(item)}</li>{/each}
            </ul>
          {:else if b.type === 'code'}<pre
              class="overflow-x-auto rounded-lg bg-muted p-3 text-xs">{b.text}</pre>
          {:else if b.type === 'table'}<table class="text-sm">
              <thead>
                <tr>
                  {#each b.headers as h}<th class="pr-3 text-left">{h}</th>{/each}
                </tr>
              </thead>
              <tbody>
                {#each b.rows as row}<tr>
                    {#each row as c}<td class="pr-3">{c}</td>{/each}
                  </tr>{/each}
              </tbody>
            </table>{/if}
        {/each}
      </article>
      <Card.Root class="gap-2 px-5">
        <h3 class="text-[15px]">Linked notes</h3>
        {#each note.links.filter((l) => l.path) as l}
          <ListRow onclick={() => l.path && open(l.path)}>
            <BookOpen class="text-muted-foreground" />{l.path}
          </ListRow>
        {:else}<p class={muted}>No available links.</p>{/each}
        <h3 class="text-[15px]">Backlinks</h3>
        {#each note.backlinks as bl}
          <ListRow onclick={() => open(bl.path)}>
            <BookOpen class="text-muted-foreground" />{bl.path}<small class="ml-auto">
              line {bl.line}
            </small>
          </ListRow>
        {:else}<p class={muted}>No backlinks in this view.</p>{/each}
      </Card.Root>
    {:else if tab === 'Edit'}
      <Label class={field}>
        Markdown<Textarea rows={14} class="font-mono text-xs" bind:value={draft} />
      </Label>
      <div class="flex gap-2">
        <Button disabled={busy || !dirty} onclick={() => note && save(note.path, note.digest, draft)}>
          Save note
        </Button>
        <Button
          variant="outline"
          disabled={busy || !dirty}
          onclick={() => note && (draft = note.content)}
        >
          Discard
        </Button>
      </div>
      {#if conflict}
        <Card.Root class="gap-3 px-5" role="alert" aria-label="Save conflict">
          <h3 class="text-[15px]">Someone else changed this note</h3>
          <p class={muted}>
            Your text is kept. Compare the current file (−) with your version (+), then choose.
          </p>
          <pre
            class="max-h-72 overflow-auto rounded-lg bg-muted p-3 text-xs">{#each diffLines(conflict.currentContent ?? '', conflict.proposedContent) as l}<span
                class={l.kind === 'add' ? 'text-success' : l.kind === 'remove' ? 'text-destructive' : ''}
                >{l.kind === 'add' ? '+ ' : l.kind === 'remove' ? '− ' : '  '}{l.text}
</span>{/each}</pre>
          <div class="flex flex-wrap gap-2">
            <Button
              disabled={busy}
              onclick={() =>
                conflict && save(conflict.path, conflict.currentDigest, conflict.proposedContent)}
            >
              Save my version over it
            </Button>
            <Button
              variant="outline"
              disabled={busy}
              onclick={() => {
                if (!note || !conflict) return;
                draft = conflict.proposedContent;
                const keep = conflict.proposedContent;
                void open(note.path).then(() => {
                  draft = keep;
                  tab = 'Edit';
                });
              }}
            >
              Load current and keep editing
            </Button>
          </div>
        </Card.Root>
      {/if}
    {:else}
      {#each history as r (r.id)}
        <ListRow>
          <span class="grid min-w-0 flex-1 gap-0.5">
            <strong class="font-medium">Revision {r.number}</strong>
            <small>{originLabel(r)} · {new Date(r.recordedAt).toLocaleString()}</small>
          </span>
          <Badge variant="outline" class="font-mono text-xs">{short(r.digest)}</Badge>
          {#if r.digest !== note.digest}
            <Button size="sm" variant="outline" disabled={busy} onclick={() => restore(r)}>
              Restore
            </Button>
          {:else}<small>Current</small>{/if}
        </ListRow>
      {:else}<p class={muted}>Loading history…</p>{/each}
    {/if}
  {:else}
    <div class="flex flex-wrap items-center gap-3">
      <form class="flex gap-2" onsubmit={runSearch}>
        <Input
          type="search"
          class="max-w-80"
          placeholder="Search exact words…"
          aria-label="Search knowledge"
          bind:value={query}
        />
        <Button type="submit" variant="outline" disabled={busy}>Search</Button>
      </form>
      <Button class="ml-auto" onclick={() => (creating = !creating)}><Plus />New note</Button>
    </div>
    {#if creating}
      <Card.Root class="max-w-190 gap-3 px-5">
        <Label class={field}>
          Path<Input
            placeholder={projectKey ? `projects/${projectKey}/note.md` : 'shared/note.md'}
            bind:value={newPath}
          />
        </Label>
        <Label class={field}>Markdown<Textarea rows={8} bind:value={draft} /></Label>
        <Button
          class="justify-self-start"
          disabled={busy || !newPath.trim()}
          onclick={() => save(newPath.trim(), null, draft)}
        >
          Create note
        </Button>
      </Card.Root>
    {/if}
    {#if found}
      <h3 class="text-[15px]">
        {found.status === 'no_match'
          ? 'No matches'
          : `${found.results.length} matches in ${found.matchedFiles} of ${found.searchedFiles} notes`}
      </h3>
      {#if found.status === 'partial'}<p role="alert" class="text-sm text-destructive">
          Some notes could not be read: {found.unreadable.join(', ')}
        </p>{/if}
      {#each found.results as hit}
        <ListRow onclick={() => open(hit.path)} aria-label={`${hit.path}:${hit.line}`}>
          <span class="grid min-w-0 flex-1 gap-0.5">
            <strong class="font-medium">{hit.path}:{hit.line}</strong>
            <small>{hit.heading ?? 'No heading'} · {short(hit.digest)}</small>
            <pre class="text-xs whitespace-pre-wrap text-muted-foreground">{hit.excerpt}</pre>
          </span>
        </ListRow>
      {/each}
    {/if}
    {#if tree}
      <h3 class="text-[15px]">
        {tree.scope ? `Project ${tree.scope} and shared notes` : 'Entire vault'}
      </h3>
      {#each tree.files as f (f.path)}
        {#if f.kind === 'note'}
          <ListRow onclick={() => open(f.path)}>
            <BookOpen class="text-muted-foreground" />{f.path}
          </ListRow>
        {:else}
          <ListRow
            onclick={() =>
              window.open(
                `/api/knowledge/raw?path=${encodeURIComponent(f.path)}${projectKey ? '&projectKey=' + projectKey : ''}`,
              )}
          >
            <Paperclip class="text-muted-foreground" />{f.path}<small class="ml-auto">
              {f.size} bytes
            </small>
          </ListRow>
        {/if}
      {:else}<p class={muted}>No knowledge notes yet.</p>{/each}
    {/if}
  {/if}
</section>
