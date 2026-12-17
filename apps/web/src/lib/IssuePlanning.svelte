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
  import { Pencil, Link2 } from '@lucide/svelte';
  import { newIdempotencyKey } from './dataSource';
  import type { Issue } from './fixtures';
  import type { Workspace } from './workspace.svelte';

  let { ui, i, draft = $bindable() }: { ui: Workspace; i: Issue; draft: PlanningDraft } = $props();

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

<div class="stack planning">
  {#if !ui.isHttp}
    <p class="note" role="note">
      Simulated in this browser: scope and prerequisite edits follow the local API’s rules but are kept
      in browser storage only. Nothing is sent to a server.
    </p>
  {/if}
  {#if lockReason}<p class="note" role="note">{lockReason}</p>{/if}

  {#if effect === 'scope'}
    <p class="effect" role="status">
      New scope saved. The issue returned to Backlog. Earlier authorization, runs and reviews belong to
      the previous scope and do not complete this one; they stay in history. Nothing was started.
    </p>
  {:else if effect === 'dependencies'}
    <p class="effect" role="status">
      Prerequisites saved. The title, description and acceptance criteria are unchanged (same scope), but
      the issue returned to Backlog: it needs authorizing again, and a new run must be reviewed and
      accepted before it can be completed. Nothing was assigned or started.
    </p>
  {/if}

  <section class="stack block" aria-label="Current scope">
    <div class="row wrap">
      <h3>Current scope</h3>
      {#if shortScope}<small title={i.scopeId}>scope {shortScope}</small>{/if}
      <button
        class="link push"
        disabled={Boolean(lockReason) || ui.busy || draft.editingScope}
        onclick={editScope}
      >
        <Pencil />Edit scope
      </button>
    </div>
    <strong class="text">{i.title}</strong>
    <div class="stack tight">
      <small>Description</small>
      <p class="text">{i.description || 'No description.'}</p>
    </div>
    <div class="stack tight">
      <small>Acceptance criteria</small>
      <p class="text">{i.criteria || 'No acceptance criteria yet.'}</p>
    </div>
    {#if leftReview && accepted}
      <p class="note" role="note">
        Accepted {label(accepted)} is kept in history, but the issue has left review, so that acceptance no
        longer completes the issue. Completion needs a new run whose result is reviewed and accepted.
      </p>
    {:else if earlierAccepted && head}
      <p class="note" role="note">
        {label(earlierAccepted)} was accepted earlier and is kept as history; only the head revision ({label(
          head,
        )}) can complete the issue, once accepted.
      </p>
    {/if}
  </section>

  {#if draft.editingScope}
    <form class="stack panel" aria-label="Edit scope" onsubmit={saveScope}>
      <p>
        Saving a changed title, description or acceptance criteria creates a new immutable scope. The
        issue returns to Backlog, and earlier authorization, runs and reviews no longer count toward
        completing it. Earlier scopes, revisions and reviews stay in history. Nothing starts
        automatically.
      </p>
      <label>Scope title<input bind:value={draft.title} disabled={ui.busy} /></label>
      <label>
        Scope description<textarea bind:value={draft.description} disabled={ui.busy}></textarea>
      </label>
      <label>
        Scope acceptance criteria<textarea bind:value={draft.criteria} disabled={ui.busy}></textarea>
      </label>
      {#if !draft.title.trim()}<small>A title is required.</small>{/if}
      {#if draft.scopeNote}<p class="note">{draft.scopeNote}</p>{/if}
      <div class="row wrap">
        <button
          type="button"
          class="secondary"
          disabled={ui.busy}
          aria-label="Cancel scope edit"
          onclick={() => {
            draft.editingScope = false;
            draft.scopeNote = '';
          }}
        >
          Cancel
        </button>
        <button
          class="primary push"
          disabled={ui.busy || Boolean(lockReason) || !draft.title.trim() || !scopeDirty}
        >
          Save new scope
        </button>
      </div>
    </form>
  {/if}

  <section class="stack block" aria-label="Prerequisites">
    <div class="row wrap">
      <h3>Prerequisites</h3>
      <button
        class="link push"
        disabled={Boolean(lockReason) || ui.busy || draft.editingDeps}
        onclick={editDeps}
      >
        <Link2 />Edit prerequisites
      </button>
    </div>
    {#if !prerequisites.length}
      <p>No prerequisites. This issue does not wait on other issues.</p>
    {:else}
      <p class:waiting={waiting.length > 0}>
        {waiting.length
          ? `Waiting on ${waiting.length} of ${prerequisites.length} prerequisite${prerequisites.length === 1 ? '' : 's'}. Authorizing, starting a run, requesting changes and completing are refused until each is Done.`
          : 'All prerequisites are done.'}
      </p>
      {#each prerequisites as p (p.id)}
        {#if p.issue}
          {@const target = p.issue}
          <button class="line" onclick={() => ui.review(target.key)}>
            <small>{target.key}</small>{target.title}<span
              class="push chip"
              class:open={target.state !== 'Done'}
            >
              {target.state}
            </span>
          </button>
        {:else}
          <div class="line">
            <small>{p.id}</small>Not loaded in this workspace<span class="push chip open">Unknown</span>
          </div>
        {/if}
      {/each}
    {/if}
    <small>
      Prerequisites are explicit. Subissues are not added here; a parent already waits for its open
      subissues before completion.
    </small>
  </section>

  {#if draft.editingDeps}
    <form class="stack panel" aria-label="Edit prerequisites" onsubmit={saveDeps}>
      <p>
        Saving prerequisites keeps the current scope but returns the issue to Backlog. Nothing is
        assigned or started. The server refuses cycles, including ones through subissues.
      </p>
      {#if candidates.length}
        <fieldset class="stack tight options">
          <legend>Same-project issues</legend>
          {#each candidates as c (c.id)}
            <label class="option">
              <input
                type="checkbox"
                checked={draft.selected.includes(c.id)}
                disabled={ui.busy}
                onchange={(e) => toggle(c.id, e.currentTarget.checked)}
              /><span class="grow">{c.key} · {c.title}</span><small>{c.state}</small>
            </label>
          {/each}
        </fieldset>
      {:else}
        <p>No other issues in this project.</p>
      {/if}
      {#if draft.depsNote}<p class="note">{draft.depsNote}</p>{/if}
      <div class="row wrap">
        <button
          type="button"
          class="secondary"
          disabled={ui.busy}
          aria-label="Cancel prerequisite edit"
          onclick={() => {
            draft.editingDeps = false;
            draft.depsNote = '';
          }}
        >
          Cancel
        </button>
        <button class="primary push" disabled={ui.busy || Boolean(lockReason) || !depsDirty}>
          Save prerequisites
        </button>
      </div>
    </form>
  {/if}

  {#if requiredBy.length}
    <section class="stack block" aria-label="Required by">
      <h3>Required by</h3>
      {#each requiredBy as r (r.id)}
        <button class="line" onclick={() => ui.review(r.key)}>
          <small>{r.key}</small>{r.title}<span class="push chip">{r.state}</span>
        </button>
      {/each}
    </section>
  {/if}
</div>

<style>
  .planning {
    gap: 14px;
    min-width: 0;
  }
  .block {
    gap: 8px;
    min-width: 0;
  }
  .tight {
    gap: 4px;
  }
  .text {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  .note,
  .effect,
  .waiting {
    padding: 10px 12px;
    border-radius: 10px;
    border: 1px solid var(--line);
    font-size: 13px;
    overflow-wrap: anywhere;
  }
  .waiting,
  .note {
    border-color: #6b4e2b;
    background: #281f16;
    color: #ffe3ba;
  }
  .chip.open {
    color: #ffe3ba;
  }
  fieldset {
    border: 0;
    padding: 0;
    margin: 0;
    min-width: 0;
  }
  legend {
    font-size: 13px;
    color: #b5c2d3;
    margin-bottom: 6px;
  }
  .option {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .line {
    min-width: 0;
    overflow-wrap: anywhere;
  }
</style>
