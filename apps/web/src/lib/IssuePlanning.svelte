<script lang="ts" module>
  type ScopeBase = {
    version: number;
    scopeId: string;
    title: string;
    description: string;
    criteria: string;
  };

  type EditEffect = {
    kind: 'scope' | 'dependencies';
    issueId: string;
    version: number;
    scopeId: string;
    state: string;
  };

  /**
   * Scope and prerequisite drafts of one open issue panel. The panel owns it, so switching tabs
   * keeps each draft, its pinned base and its editor identity (the retry key of an unresolved
   * save). Opening another issue or reopening the panel starts a new one.
   */
  export type PlanningDraft = {
    /**
     * What the owner's last successful edit did, pinned to the exact issue its receipt returned.
     * It is shown only while the current issue is still that issue (same version, scope and
     * state), so a later authorization, run or change elsewhere never leaves a stale claim.
     */
    effect: EditEffect | null;
    editingScope: boolean;
    title: string;
    description: string;
    criteria: string;
    /** The issue as the owner saw it when the draft began; a save pins its version and scope. */
    scopeBase: ScopeBase;
    scopeNote: string;
    /** This editor's identity: its retries resend one intent; a reopened editor starts another. */
    scopeForm: string;
    editingDeps: boolean;
    selected: string[];
    depsBase: { version: number; scopeId: string; ids: string[] };
    depsNote: string;
    depsForm: string;
  };

  export function planningDraft(): PlanningDraft {
    return {
      effect: null,
      editingScope: false,
      title: '',
      description: '',
      criteria: '',
      scopeBase: { version: 0, scopeId: '', title: '', description: '', criteria: '' },
      scopeNote: '',
      scopeForm: '',
      editingDeps: false,
      selected: [],
      depsBase: { version: 0, scopeId: '', ids: [] },
      depsNote: '',
      depsForm: '',
    };
  }
</script>

<script lang="ts">
  import Pencil from '@lucide/svelte/icons/pencil';
  import Link2 from '@lucide/svelte/icons/link-2';
  import { newIdempotencyKey } from './dataSource';
  import type { Issue } from './fixtures';
  import type { Workspace } from './workspace.svelte';
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Badge } from '#lib/components/ui/badge/index.ts';
  import { Input } from '#lib/components/ui/input/index.ts';
  import { Label } from '#lib/components/ui/label/index.ts';
  import { Textarea } from '#lib/components/ui/textarea/index.ts';
  import * as Card from '#lib/components/ui/card/index.ts';
  import ListRow from '#lib/components/ListRow.svelte';
  import Notice from '#lib/components/Notice.svelte';

  let { ui, i, draft = $bindable() }: { ui: Workspace; i: Issue; draft: PlanningDraft } = $props();

  const h3 = 'text-[15px] font-semibold tracking-tight';
  const text = 'whitespace-pre-wrap [overflow-wrap:anywhere]';
  const caption = 'text-xs text-muted-foreground';
  const fieldLabel = 'grid gap-2 text-[13px] text-neutral-300';
  // The server refuses scope and prerequisite edits on archived projects and during a run.
  const archived = $derived(ui.archived(i.key));
  const running = $derived(Boolean(i.activeRun) || (!ui.isHttp && i.state === 'In progress'));
  const lockReason = $derived(
    archived
      ? 'This project is archived. Restore it to edit scope or prerequisites.'
      : running
        ? 'Scope and prerequisites are locked while a run is active.'
        : '',
  );
  const prerequisites = $derived(ui.prerequisites(i));
  const waiting = $derived(ui.openPrerequisites(i));
  const requiredBy = $derived(ui.requiredBy(i));
  const number = (x: Issue) => x.number ?? Number(x.key.split('-')[1] ?? 0);
  // Same-project issues by stable ID. The server owns cycle and project validation.
  const candidates = $derived(
    ui.data.issues
      .filter((x) => x.projectKey === i.projectKey && x.id !== i.id)
      .sort((a, b) => number(a) - number(b)),
  );
  const label = (r: Issue['revisions'][number]) => `v${r.number ?? i.revisions.indexOf(r) + 1}`;
  const head = $derived(i.revisions.at(-1));
  const accepted = $derived([...i.revisions].reverse().find((r) => r.verdict === 'Accepted'));
  // Completion needs the issue in review with its head revision accepted. Revisions do not
  // record their scope here, so only the issue's state and the head position are used:
  // once the issue has left review, no earlier acceptance completes it.
  const leftReview = $derived(Boolean(accepted) && !['In review', 'Done'].includes(i.state));
  const earlierAccepted = $derived(
    i.state === 'In review' && Boolean(accepted) && accepted !== head ? accepted : undefined,
  );
  const shortScope = $derived(i.scopeId ? i.scopeId.slice(0, 8) : '');

  const scopeDirty = $derived(
    draft.title.trim() !== draft.scopeBase.title ||
      draft.description !== draft.scopeBase.description ||
      draft.criteria !== draft.scopeBase.criteria,
  );

  function receipt(kind: EditEffect['kind'], saved: Issue): EditEffect {
    return {
      kind,
      issueId: saved.id,
      version: saved.version,
      scopeId: saved.scopeId ?? '',
      state: saved.state,
    };
  }

  // The saved effect still describes the current issue only while nothing has changed it since.
  // Derived (never written back), so refreshes cannot loop and a moved-on issue never resurrects it.
  const effect = $derived(
    draft.effect &&
      draft.effect.state === 'Backlog' &&
      draft.effect.issueId === i.id &&
      draft.effect.version === i.version &&
      draft.effect.scopeId === (i.scopeId ?? '') &&
      draft.effect.state === i.state
      ? draft.effect.kind
      : '',
  );

  function snapshot(x: Issue): ScopeBase {
    return {
      version: x.version,
      scopeId: x.scopeId ?? '',
      title: x.title,
      description: x.description,
      criteria: x.criteria,
    };
  }

  function editScope() {
    draft.scopeBase = snapshot(i);
    draft.title = i.title;
    draft.description = i.description;
    draft.criteria = i.criteria;
    draft.scopeNote = '';
    draft.effect = null;
    draft.scopeForm = newIdempotencyKey();
    draft.editingScope = true;
  }

  async function saveScope(e: SubmitEvent) {
    e.preventDefault();
    if (!draft.title.trim() || !scopeDirty || lockReason || ui.busy) return;
    const id = i.id;
    draft.scopeNote = '';
    const fields = {
      title: draft.title.trim(),
      description: draft.description,
      criteria: draft.criteria,
    };
    const saved = await ui.updateIssueScope(i, fields, draft.scopeBase, draft.scopeForm);
    if (saved) {
      draft.editingScope = false;
      draft.effect = receipt('scope', saved);
      return;
    }
    if (ui.hasPendingIntent('issue.update', id)) {
      draft.scopeNote =
        'The outcome is unknown; the change may have been saved. Your draft is kept. ' +
        'Saving again resends the same request, which the server never applies twice.';
      return;
    }
    // A settled refusal, or a replay that no longer matches the issue, keeps the draft. If the
    // issue changed, show the newer state; only the owner's next deliberate save applies it.
    const now = ui.findOptional(id);
    const base = draft.scopeBase;
    if (now && (now.version !== base.version || (now.scopeId ?? '') !== base.scopeId)) {
      const scopeMoved = (now.scopeId ?? '') !== base.scopeId;
      draft.scopeBase = snapshot(now);
      // Rebased on a scope that already reads as the draft, Save stays disabled: say so rather
      // than promise a save, and never call this draft's own earlier commit a newer scope.
      draft.scopeNote = !scopeDirty
        ? `The current scope (v${now.version}, ${now.state}) already matches your draft, so there is ` +
          'nothing new to save. Change a field to save a new scope, or Cancel to keep the current one.'
        : `This issue changed elsewhere (now v${now.version}` +
          (scopeMoved ? ', with a newer scope shown above' : '') +
          '). Your draft is kept; save again to replace it.';
    }
  }

  const sameSet = (a: string[], b: string[]) =>
    a.length === b.length && [...a].sort().every((x, n) => x === [...b].sort()[n]);
  const depsDirty = $derived(!sameSet(draft.selected, draft.depsBase.ids));

  function editDeps() {
    draft.depsBase = {
      version: i.version,
      scopeId: i.scopeId ?? '',
      ids: [...(i.dependencyIds ?? [])],
    };
    draft.selected = [...(i.dependencyIds ?? [])];
    draft.depsNote = '';
    draft.effect = null;
    draft.depsForm = newIdempotencyKey();
    draft.editingDeps = true;
  }

  function toggle(id: string, on: boolean) {
    const rest = draft.selected.filter((x) => x !== id);
    draft.selected = on ? [...rest, id] : rest;
  }

  async function saveDeps(e: SubmitEvent) {
    e.preventDefault();
    if (!depsDirty || lockReason || ui.busy) return;
    const id = i.id;
    draft.depsNote = '';
    const saved = await ui.setIssueDependencies(i, draft.selected, draft.depsBase, draft.depsForm);
    if (saved) {
      draft.editingDeps = false;
      draft.effect = receipt('dependencies', saved);
      return;
    }
    if (ui.hasPendingIntent('issue.dependencies', id)) {
      draft.depsNote =
        'The outcome is unknown; the change may have been saved. Your selection is kept. ' +
        'Saving again resends the same request, which the server never applies twice.';
      return;
    }
    const now = ui.findOptional(id);
    const base = draft.depsBase;
    if (now && (now.version !== base.version || (now.scopeId ?? '') !== base.scopeId)) {
      draft.depsBase = {
        version: now.version,
        scopeId: now.scopeId ?? '',
        ids: [...(now.dependencyIds ?? [])],
      };
      draft.depsNote = !depsDirty
        ? `The current prerequisites (v${now.version}, ${now.state}) already match your selection, so ` +
          'there is nothing new to save. Change the selection to save new prerequisites, or Cancel ' +
          'to keep the current ones.'
        : `This issue changed elsewhere (now v${now.version}). Your selection is kept; save again to apply it.`;
    }
  }
</script>

<div class="flex min-w-0 flex-col gap-3.5">
  {#if !ui.isHttp}
    <Notice role="note">
      Simulated in this browser: scope and prerequisite edits follow the local API’s rules but are kept
      in browser storage only. Nothing is sent to a server.
    </Notice>
  {/if}
  {#if lockReason}<Notice role="note">{lockReason}</Notice>{/if}

  {#if effect === 'scope'}
    <Notice tone="neutral" role="status">
      New scope saved. The issue returned to Backlog. Earlier authorization, runs and reviews belong to
      the previous scope and do not complete this one; they stay in history. Nothing was started.
    </Notice>
  {:else if effect === 'dependencies'}
    <Notice tone="neutral" role="status">
      Prerequisites saved. The title, description and acceptance criteria are unchanged (same scope), but
      the issue returned to Backlog: it needs authorizing again, and a new run must be reviewed and
      accepted before it can be completed. Nothing was assigned or started.
    </Notice>
  {/if}

  <section class="flex min-w-0 flex-col gap-2" aria-label="Current scope">
    <div class="flex flex-wrap items-center gap-2.5">
      <h3 class={h3}>Current scope</h3>
      {#if shortScope}<small class="font-mono text-xs text-muted-foreground" title={i.scopeId}>
          scope {shortScope}
        </small>{/if}
      <Button
        variant="link"
        class="ml-auto"
        disabled={Boolean(lockReason) || ui.busy || draft.editingScope}
        onclick={editScope}
      >
        <Pencil />Edit scope
      </Button>
    </div>
    <strong class={text + ' font-medium'}>{i.title}</strong>
    <div class="flex flex-col gap-1">
      <small class={caption}>Description</small>
      <p class={text + ' text-muted-foreground'}>{i.description || 'No description.'}</p>
    </div>
    <div class="flex flex-col gap-1">
      <small class={caption}>Acceptance criteria</small>
      <p class={text + ' text-muted-foreground'}>{i.criteria || 'No acceptance criteria yet.'}</p>
    </div>
    {#if leftReview && accepted}
      <Notice role="note">
        Accepted {label(accepted)} is kept in history, but the issue has left review, so that acceptance no
        longer completes the issue. Completion needs a new run whose result is reviewed and accepted.
      </Notice>
    {:else if earlierAccepted && head}
      <Notice role="note">
        {label(earlierAccepted)} was accepted earlier and is kept as history; only the head revision ({label(
          head,
        )}) can complete the issue, once accepted.
      </Notice>
    {/if}
  </section>

  {#if draft.editingScope}
    <Card.Root class="gap-4 px-5">
      <form class="flex flex-col gap-4" aria-label="Edit scope" onsubmit={saveScope}>
        <p class="text-muted-foreground">
          Saving a changed title, description or acceptance criteria creates a new immutable scope. The
          issue returns to Backlog, and earlier authorization, runs and reviews no longer count toward
          completing it. Earlier scopes, revisions and reviews stay in history. Nothing starts
          automatically.
        </p>
        <Label class={fieldLabel}>
          Scope title<Input bind:value={draft.title} disabled={ui.busy} />
        </Label>
        <Label class={fieldLabel}>
          Scope description<Textarea bind:value={draft.description} disabled={ui.busy} />
        </Label>
        <Label class={fieldLabel}>
          Scope acceptance criteria<Textarea bind:value={draft.criteria} disabled={ui.busy} />
        </Label>
        {#if !draft.title.trim()}<small class="text-xs text-muted-foreground">
            A title is required.
          </small>{/if}
        {#if draft.scopeNote}<Notice>{draft.scopeNote}</Notice>{/if}
        <div class="flex flex-wrap items-center gap-2.5">
          <Button
            variant="outline"
            disabled={ui.busy}
            aria-label="Cancel scope edit"
            onclick={() => {
              draft.editingScope = false;
              draft.scopeNote = '';
            }}
          >
            Cancel
          </Button>
          <Button
            type="submit"
            class="ml-auto"
            disabled={ui.busy || Boolean(lockReason) || !draft.title.trim() || !scopeDirty}
          >
            Save new scope
          </Button>
        </div>
      </form>
    </Card.Root>
  {/if}

  <section class="flex min-w-0 flex-col gap-2" aria-label="Prerequisites">
    <div class="flex flex-wrap items-center gap-2.5">
      <h3 class={h3}>Prerequisites</h3>
      <Button
        variant="link"
        class="ml-auto"
        disabled={Boolean(lockReason) || ui.busy || draft.editingDeps}
        onclick={editDeps}
      >
        <Link2 />Edit prerequisites
      </Button>
    </div>
    {#if !prerequisites.length}
      <p class="text-muted-foreground">No prerequisites. This issue does not wait on other issues.</p>
    {:else if waiting.length}
      <Notice>
        {`Waiting on ${waiting.length} of ${prerequisites.length} prerequisite${prerequisites.length === 1 ? '' : 's'}. Authorizing, starting a run, requesting changes and completing are refused until each is Done.`}
      </Notice>
    {:else}
      <p class="text-muted-foreground">All prerequisites are done.</p>
    {/if}
    {#each prerequisites as p (p.id)}
      {#if p.issue}
        {@const target = p.issue}
        <ListRow class="[overflow-wrap:anywhere]" onclick={() => ui.review(target.key)}>
          <small>{target.key}</small>{target.title}<Badge
            class="ml-auto"
            variant={target.state !== 'Done' ? 'warning' : 'secondary'}
          >
            {target.state}
          </Badge>
        </ListRow>
      {:else}
        <ListRow>
          <small>{p.id}</small>Not loaded in this workspace<Badge class="ml-auto" variant="warning">
            Unknown
          </Badge>
        </ListRow>
      {/if}
    {/each}
    <small class="text-xs text-muted-foreground">
      Prerequisites are explicit. Subissues are not added here; a parent already waits for its open
      subissues before completion.
    </small>
  </section>

  {#if draft.editingDeps}
    <Card.Root class="gap-4 px-5">
      <form class="flex flex-col gap-4" aria-label="Edit prerequisites" onsubmit={saveDeps}>
        <p class="text-muted-foreground">
          Saving prerequisites keeps the current scope but returns the issue to Backlog. Nothing is
          assigned or started. The server refuses cycles, including ones through subissues.
        </p>
        {#if candidates.length}
          <fieldset class="flex min-w-0 flex-col gap-1">
            <legend class="mb-1.5 text-[13px] text-neutral-300">Same-project issues</legend>
            {#each candidates as c (c.id)}
              <label
                class="flex min-w-0 cursor-pointer items-center gap-2.5 rounded-md px-1 py-1.5 [overflow-wrap:anywhere] hover:bg-muted/40"
              >
                <input
                  type="checkbox"
                  class="size-4 accent-(--primary)"
                  checked={draft.selected.includes(c.id)}
                  disabled={ui.busy}
                  onchange={(e) => toggle(c.id, e.currentTarget.checked)}
                /><span class="min-w-0 flex-1">{c.key} · {c.title}</span><small
                  class="text-xs text-muted-foreground"
                >
                  {c.state}
                </small>
              </label>
            {/each}
          </fieldset>
        {:else}
          <p class="text-muted-foreground">No other issues in this project.</p>
        {/if}
        {#if draft.depsNote}<Notice>{draft.depsNote}</Notice>{/if}
        <div class="flex flex-wrap items-center gap-2.5">
          <Button
            variant="outline"
            disabled={ui.busy}
            aria-label="Cancel prerequisite edit"
            onclick={() => {
              draft.editingDeps = false;
              draft.depsNote = '';
            }}
          >
            Cancel
          </Button>
          <Button type="submit" class="ml-auto" disabled={ui.busy || Boolean(lockReason) || !depsDirty}>
            Save prerequisites
          </Button>
        </div>
      </form>
    </Card.Root>
  {/if}

  {#if requiredBy.length}
    <section class="flex min-w-0 flex-col gap-2" aria-label="Required by">
      <h3 class={h3}>Required by</h3>
      {#each requiredBy as r (r.id)}
        <ListRow onclick={() => ui.review(r.key)}>
          <small>{r.key}</small>{r.title}<Badge class="ml-auto" variant="secondary">{r.state}</Badge>
        </ListRow>
      {/each}
    </section>
  {/if}
</div>
