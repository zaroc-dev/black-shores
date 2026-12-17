<script lang="ts">
  import {
    Ellipsis,
    GripVertical,
    LockKeyhole,
    Plus,
    ChevronRight,
    ChevronDown,
    GitBranch,
    SlidersHorizontal,
    Inbox,
    PanelsTopLeft,
    ChartNoAxesColumn,
    Check,
    Pencil,
    Trash2,
  } from '@lucide/svelte';
  import { priorities, stages, type Issue, type Stage } from './fixtures';
  import { flip } from 'svelte/animate';
  import { slide } from 'svelte/transition';
  import { prefersReducedMotion } from 'svelte/motion';
  import { locked } from './boardMoves';
  import { newIdempotencyKey } from './dataSource';
  import type { Workspace } from './workspace.svelte';
  import Avatar from './Avatar.svelte';
  import Gallery from './Gallery.svelte';
  import Directory from './Directory.svelte';

  let { ui }: { ui: Workspace } = $props();
  let query = $state(''),
    agent = $state(''),
    priority = $state(''),
    status = $state(''),
    epic = $state(''),
    filters = $state(false);
  let expanded = $state<Record<string, boolean>>({});
  const all = $derived(ui.view === 'My issues');
  const project = $derived(ui.current);
  const tab = $derived(all ? 'List' : ui.tab);
  const issues = $derived(ui.data.issues.filter((i) => all || i.key.startsWith(project.key + '-')));
  const filtering = $derived(!!(query || agent || priority || status || epic));
  const archived = $derived(!all && Boolean(project.archivedAt));
  // Filter choices are stable epic IDs; titles are display only.
  const epicChoices = $derived(
    all
      ? [
          ...new Map(
            issues.filter((i) => i.epicId).map((i) => [i.epicId!, { id: i.epicId!, title: i.epic }]),
          ).values(),
        ]
      : project.epics,
  );
  // Project details draft. `base` is the project as the owner last saw it: its version is what a
  // save expects, so a refresh never silently rebases an unsaved draft onto newer state.
  let projectName = $state(''),
    projectAbout = $state(''),
    base = $state({ key: '', version: 0, name: '', about: '' }),
    detailsNote = $state('');
  // This form's identity: its retries resend one intent; a remounted form starts another.
  const detailsForm = newIdempotencyKey();
  function loadDetails() {
    base = { key: project.key, version: project.version, name: project.name, about: project.about };
    projectName = project.name;
    projectAbout = project.about;
    detailsNote = '';
  }
  $effect(() => {
    // Follow the server only while there is no unsaved draft: the inputs are untouched, or they
    // already match what the server shows. An unresolved save keeps its draft for retry.
    const untouched = projectName === base.name && projectAbout === base.about;
    const matches = projectName.trim() === project.name && projectAbout === project.about;
    if (
      base.key !== project.key ||
      ((untouched || matches) &&
        base.version !== project.version &&
        !ui.hasPendingIntent('project.update', project.key))
    ) {
      loadDetails();
    }
  });

  async function saveDetails() {
    const target = project;
    detailsNote = '';
    const draft = { name: projectName.trim(), about: projectAbout };
    if (await ui.updateProject(target, draft.name, draft.about, base.version, detailsForm)) return;
    // An unknown outcome keeps the draft and its original version for retry. A settled failure,
    // such as a conflict, shows what changed; only the owner's next save applies the draft over it.
    if (ui.hasPendingIntent('project.update', target.key) || project.key !== target.key) return;
    if (project.version !== base.version) {
      base = { key: project.key, version: project.version, name: project.name, about: project.about };
      detailsNote = `The project is now named “${project.name}”. Your draft is kept; save again to apply it.`;
    }
  }

  function matches(i: Issue) {
    return (
      (!query || (i.key + ' ' + i.title).toLowerCase().includes(query.toLowerCase())) &&
      (!agent || agent === i.agent) &&
      (!priority || priority === i.priority) &&
      (!status || status === i.state) &&
      (!epic || epic === i.epicId)
    );
  }

  const children = (i: Issue) => issues.filter((c) => c.parent === i.key);
  const roots = $derived(issues.filter((i) => !i.parent && (matches(i) || children(i).some(matches))));
  const colors = ['#8292a7', '#b3c6de', '#e9bb78', '#fd91a1', '#b5a4ff', '#6cd3b3', '#748294'];
  let dragging = $state<Issue>();
  let over = $state<Stage>();
  let before = $state<string>();
  const duration = $derived(prefersReducedMotion.current ? 0 : 170);

  function start(e: DragEvent, i: Issue) {
    if (!e.dataTransfer || locked(i) || ui.busy || ui.archived(i.key)) {
      e.preventDefault();
      return;
    }
    e.dataTransfer.effectAllowed = 'move';
    e.dataTransfer.setData('text/plain', i.key);
    dragging = i;
  }

  function finish() {
    dragging = undefined;
    before = undefined;
    over = undefined;
  }

  function hover(e: DragEvent, stage: Stage) {
    if (!dragging) return;
    e.preventDefault();
    over = stage;
    const column = e.currentTarget as HTMLElement;
    const next = Array.from(column.querySelectorAll<HTMLElement>('[data-card]')).find((el) => {
      const rect = el.getBoundingClientRect();
      return el.dataset.card !== dragging?.key && e.clientY < rect.top + rect.height / 2;
    });
    before = next?.dataset.card;
  }

  function drop(e: DragEvent, stage: Stage) {
    if (!dragging) return;
    hover(e, stage);
    const target = dragging;
    const anchor = before;
    finish();
    void ui.move(target, stage, anchor);
  }

  function choose(i: Issue, select: HTMLSelectElement) {
    const value = select.value;
    select.value = '';
    const peers = roots.filter((c) => c.state === i.state);
    const index = peers.indexOf(i);
    if (value === 'up' && peers[index - 1]) void ui.move(i, i.state, peers[index - 1].key);
    else if (value === 'down') void ui.move(i, i.state, peers[index + 2]?.key);
    else if (stages.includes(value as Stage)) void ui.move(i, value as Stage);
  }

  function clear() {
    query = agent = priority = status = epic = '';
  }

  function create() {
    ui.item = '';
    ui.drawer = 'New issue';
  }
</script>

{#snippet state(i: Issue)}
  <span class="row indicator"><i style:--tone={colors[stages.indexOf(i.state)]}></i>{i.state}</span>
{/snippet}
{#snippet card(i: Issue)}
  {@const kids = children(i)}
  {@const visible = filtering && !matches(i) ? kids.filter(matches) : kids}
  {@const open = (filtering && !matches(i) && visible.length > 0) || !!expanded[i.key]}
  {@const peers = roots.filter((c) => c.state === i.state)}
  {@const frozen = ui.archived(i.key)}
  <article class:dragging={dragging === i}>
    {#if locked(i)}
      <span
        class="grip lock"
        title={(i.agent || 'Worker') + ' is working · Stop the run to move this issue'}
      >
        <LockKeyhole />
      </span>
    {:else}
      <span class="grip handle"><GripVertical /></span>
      <label class="moves" title="Move issue">
        <Ellipsis />
        <select
          aria-label={'Move ' + i.key}
          title={frozen ? 'Restore the project to move its issues' : undefined}
          disabled={ui.busy || frozen}
          onchange={(e) => choose(i, e.currentTarget)}
        >
          <option value="" disabled selected>Move {i.key}</option>
          {#if peers[0] !== i}<option value="up">Move up</option>{/if}
          {#if peers.at(-1) !== i}<option value="down">Move down</option>{/if}
          {#each stages.filter((s) => s !== i.state && s !== 'Cancelled') as stage}
            {@const option = ui.moveOption(i, stage)}
            {#if option.action}<option value={stage}>{stage} · {option.action}</option>{/if}
          {/each}
        </select>
      </label>
    {/if}
    <button
      class="issue"
      aria-describedby={locked(i) ? 'run-lock' : undefined}
      draggable={!locked(i) && !ui.busy && !frozen}
      ondragstart={(e) => start(e, i)}
      ondragend={finish}
      onclick={() => ui.review(i.key)}
    >
      <span class="row">
        <small class="identifier">{i.key}</small>{#if ui.pending.some((d) => d.key === i.key)}<Inbox
            size={13}
          />{/if}<span class="push">
          <Avatar name={i.agent} />
        </span>
      </span>
      <strong>{i.title}</strong>
      {#if i.activeRun}
        <span class="run-meta">
          <span class="row">
            <small>{i.run?.message || 'Running fixture…'}</small>
            <small class="push">{i.run?.progress ?? 0}%</small>
          </span>
          <progress value={i.run?.progress ?? 0} max="100"></progress>
        </span>
      {/if}
      <span class="row meta">
        <ChartNoAxesColumn
          class={i.priority === 'High' || i.priority === 'Urgent' ? 'high' : ''}
        />{i.priority}
        {#if i.artifact}<span class="row push"><PanelsTopLeft />v{i.revisions.length}</span>{/if}
      </span>
      {#if ui.openPrerequisites(i).length}
        <small class="reason">Waiting on {ui.openPrerequisites(i).length}</small>
      {/if}
    </button>
    {#if kids.length}
      <button
        class="sub row"
        disabled={filtering && !matches(i)}
        aria-expanded={open}
        onclick={() => (expanded[i.key] = !open)}
      >
        {#if open}<ChevronDown />{:else}<ChevronRight />{/if}<GitBranch />{kids.filter(
          (c) => c.state === 'Done',
        ).length}/{kids.length} subissues
        {#if filtering}<small>{kids.filter(matches).length} matched</small>{/if}
      </button>
      {#if open}
        <div transition:slide={{ duration }}>
          {#each visible as child}
            <button class="child" onclick={() => ui.review(child.key)}>
              <span class="row">
                <small>{child.key}</small><span class="push"><Avatar name={child.agent} /></span>
              </span>
              {child.title}
              <span class="row">
                {@render state(child)}{#if ui.pending.some((d) => d.key === child.key)}<Inbox />{/if}
              </span>
              {#if child.blockedReason}
                <small class="reason">{child.blockedReason}</small>
              {/if}
            </button>
          {/each}
        </div>
      {/if}
    {/if}
  </article>
{/snippet}
<section class="page">
  <div class="row wrap">
    {#if all}<h1>My issues</h1>{:else}
      <div class="chooser row">
        <span class="project-dot"></span>
        <h1>{project.name}</h1>
        <ChevronDown />
        <select
          aria-label="Switch project"
          value={project.key}
          onchange={(e) => {
            clear();
            ui.go('Project', e.currentTarget.value, tab);
          }}
        >
          {#each ui.data.projects.filter((p) => !p.archivedAt || p.key === project.key) as p}<option
              value={p.key}
            >
              {p.name}
            </option>{/each}
        </select>
      </div>
    {/if}
    <button
      class="primary push"
      disabled={ui.busy || archived || !ui.activeProjects.length}
      onclick={create}
    >
      <Plus />New issue
    </button>
  </div>
  {#if archived}
    <div class="panel row wrap archived" role="note">
      <span class="grow">
        This project is archived. Its issues, revisions and history are kept; restore it to make changes.
      </span>
      <button class="secondary" disabled={ui.busy} onclick={() => void ui.restoreProject(project)}>
        Restore project
      </button>
    </div>
  {/if}
  {#if !all}
    <div class="tabs">
      {#each ['Board', 'List', 'Epics', 'Artifacts', 'Activity', 'Knowledge', 'Settings'] as t}<button
          class:active={t === tab}
          onclick={() => {
            clear();
            ui.go('Project', project.key, t);
          }}
        >
          {t}
        </button>{/each}
    </div>
  {/if}
  {#if tab === 'Board' || tab === 'List'}
    <div class="toolbar">
      <input type="search" placeholder="Search issues…" aria-label="Search issues" bind:value={query} />
      <button class="secondary" aria-expanded={filters} onclick={() => (filters = !filters)}>
        <SlidersHorizontal />Filters
      </button>
      {#if filters}
        <select aria-label="Assignee" bind:value={agent}>
          <option value="">All assignees</option>{#each ui.data.agents as a}<option>
              {a.name}
            </option>{/each}
        </select>
        <select aria-label="Priority" bind:value={priority}>
          <option value="">All priorities</option>{#each priorities as p}<option>{p}</option>{/each}
        </select>
        <select aria-label="Status" bind:value={status}>
          <option value="">All statuses</option>{#each stages as s}<option>{s}</option>{/each}
        </select>
        <select aria-label="Epic" bind:value={epic}>
          <option value="">All epics</option>{#each epicChoices as e (e.id)}<option value={e.id}>
              {e.title}
            </option>{/each}
        </select>
      {/if}
      {#if filtering}<button class="link" onclick={clear}>Clear</button>{/if}
    </div>
    {#if tab === 'Board'}
      <span hidden id="run-lock">Stop the active run before moving this issue.</span>
      <div class="board" class:moving={!!dragging}>
        {#each stages as s, index}
          {@const group = roots.filter((i) => i.state === s)}
          {#if group.length || (!filtering && s !== 'Blocked' && s !== 'Cancelled')}
            {@const option = dragging ? ui.moveOption(dragging, s) : undefined}
            {@const target = over === s}
            <section
              class="column"
              aria-label={s}
              class:target
              class:invalid={target && !!option?.error}
              ondragover={(e) => hover(e, s)}
              ondrop={(e) => drop(e, s)}
              ondragleave={(e) => {
                if (!e.currentTarget.contains(e.relatedTarget as Node)) over = undefined;
              }}
            >
              {#if dragging && option}
                <small class="hint" class:visible={target || !!option.action}>
                  {option.action || option.error}
                </small>
              {/if}
              <div class="row column-title">
                <i style:--tone={colors[index]} class:done={s === 'Done'}>
                  {#if s === 'Done'}<Check />{/if}
                </i>{s}<small>{group.length}</small>
              </div>
              {#each group as i (i.key)}
                <div
                  animate:flip={{ duration }}
                  data-card={i.key}
                  class:insert={target && before === i.key && !!option?.action}
                >
                  {@render card(i)}
                </div>
              {:else}<div class="vacant">No issues</div>{/each}
              <div class:insert={target && !before && !!option?.action}></div>
            </section>
          {/if}
        {/each}
      </div>
      {#if !roots.length}<p>No matching issues.</p>{/if}
    {:else}
      {#each issues.filter(matches) as i}
        <button class="line" onclick={() => ui.review(i.key)}>
          <small>{i.key}</small>{#if i.parent}<GitBranch />{/if}<b class="grow">
            {i.title}
          </b>{@render state(i)}<Avatar name={i.agent} />
        </button>
      {:else}<p>No matching issues.</p>{/each}
    {/if}
  {:else if tab === 'Epics'}
    <button
      class="secondary"
      disabled={ui.busy || archived}
      onclick={() => {
        ui.item = '';
        ui.drawer = 'New epic';
      }}
    >
      <Plus />New epic
    </button>
    {#each project.epics as e (e.id)}
      {@const group = issues.filter((i) => i.epicId === e.id && !i.parent)}
      <div class="row epic">
        <button
          class="line grow"
          onclick={() => {
            ui.go('Project', project.key, 'Board');
            epic = e.id;
            filters = true;
          }}
        >
          {e.title}<small class="push">
            {group.filter((i) => i.state === 'Done').length}/{group.length} complete
          </small><ChevronRight />
        </button>
        <button
          class="icon"
          aria-label={'Rename ' + e.title}
          title="Rename epic"
          disabled={ui.busy || archived}
          onclick={() => {
            ui.epicTarget = e.id;
            ui.drawer = 'Edit epic';
          }}
        >
          <Pencil />
        </button>
        <button
          class="icon"
          aria-label={'Delete ' + e.title}
          title={group.length ? 'Move its issues out before deleting' : 'Delete empty epic'}
          disabled={ui.busy || archived}
          onclick={() => void ui.deleteEpic(e)}
        >
          <Trash2 />
        </button>
      </div>
    {:else}<p>No epics yet.</p>{/each}
  {:else if tab === 'Activity'}
    {#each issues as i}{#each i.events as event}<button class="line" onclick={() => ui.review(i.key)}>
          <small>{i.key}</small>{event}
        </button>{/each}{/each}
  {:else if tab === 'Artifacts'}<Gallery {ui} project={project.key} />
  {:else if tab === 'Knowledge'}{#key project.key}<Directory {ui} scoped />{/key}
  {:else}
    <form
      class="stack panel"
      onsubmit={(e) => {
        e.preventDefault();
        void saveDetails();
      }}
    >
      <h2>Project details</h2>
      <label>
        Project name<input required disabled={ui.busy || archived} bind:value={projectName} />
      </label>
      <label>
        Project description<textarea disabled={ui.busy || archived} bind:value={projectAbout}></textarea>
      </label>
      <small>Key {project.key} · used in issue identifiers and cannot be changed.</small>
      {#if detailsNote}<p class="note">{detailsNote}</p>{/if}
      <div class="row wrap">
        <button
          class="primary"
          disabled={ui.busy ||
            archived ||
            !projectName.trim() ||
            (projectName.trim() === project.name && projectAbout === project.about)}
        >
          Save project
        </button>
        {#if archived}
          <button
            type="button"
            class="secondary push"
            disabled={ui.busy}
            onclick={() => void ui.restoreProject(project)}
          >
            Restore project
          </button>
        {:else}
          <button
            type="button"
            class="secondary push"
            disabled={ui.busy}
            onclick={() => void ui.archiveProject(project)}
          >
            Archive project
          </button>
        {/if}
      </div>
      <small>
        Archiving hides the project from navigation and blocks new work. Issues, revisions, conversations
        and decisions are kept, and it can be restored.
      </small>
    </form>
    <div class="stack panel">
      <h2>Project permissions</h2>
      {#if ui.isHttp}
        <!-- No server endpoint stores these policies yet; never present local toggles as saved. -->
        <p>
          Issue intake, mention requests and delivery workflow are not available from the local API yet.
          Delivery stays manual: accepting a revision never triggers delivery.
        </p>
      {:else}
        <p>These controls only change the local simulation.</p>
        <label class="row">
          <input type="checkbox" bind:checked={project.intake} />Import issues assigned to the agent
          account
        </label>
        <label class="row">
          <input type="checkbox" bind:checked={project.mentions} />Allow authorized mentions to request
          intake
        </label>
        <label>
          Delivery workflow<select bind:value={project.delivery}>
            <option>Manual review</option><option>Open PR after checks</option><option>
              Approve merge separately
            </option>
          </select>
        </label>
        <small>Accepting a revision never triggers delivery.</small>
      {/if}
    </div>
  {/if}
</section>

<style>
  .chooser {
    position: relative;
  }
  .archived {
    margin: 12px 0;
    gap: 12px;
  }
  .epic {
    gap: 6px;
  }
  .chooser select {
    position: absolute;
    inset: 0;
    opacity: 0;
  }
  .chooser:focus-within {
    outline: 2px solid var(--blue);
  }
  .chooser .project-dot {
    width: 15px;
    height: 15px;
    transform: rotate(45deg);
    border-radius: 4px;
  }
  .board {
    display: flex;
    gap: 15px;
    overflow-x: auto;
    padding: 0 2px 18px;
    user-select: none;
    padding-top: 40px;
    margin-top: -24px;
  }
  .toolbar {
    position: relative;
    z-index: 1;
  }
  @media (max-width: 899px) {
    .board:not(.moving) {
      scroll-snap-type: x proximity;
    }
  }
  .column {
    position: relative;
    border-radius: 12px;
    min-height: min(390px, 52vh);
    transition:
      background 0.16s,
      box-shadow 0.16s;
  }
  .column.target {
    --drop: var(--blue);
    background: color-mix(in srgb, var(--drop) 6%, transparent);
    box-shadow: 0 0 0 4px color-mix(in srgb, var(--drop) 6%, transparent);
  }
  .column.invalid {
    --drop: #f2a6ac;
  }
  .hint {
    position: absolute;
    inset: auto 0 100%;
    font-size: 12px;
    line-height: 1.35;
    opacity: 0;
    color: var(--drop, var(--muted));
    pointer-events: none;
  }
  .hint.visible {
    opacity: 1;
  }
  .insert {
    position: relative;
  }
  .insert::before {
    content: '';
    position: absolute;
    inset: -7px 4px auto;
    height: 3px;
    border-radius: 2px;
    background: var(--blue);
    box-shadow: 0 0 10px #67bfff7a;
    z-index: 1;
  }
  article {
    position: relative;
    transition:
      border-color 0.18s,
      opacity 0.18s,
      box-shadow 0.18s;
  }
  article.dragging {
    opacity: 0.42;
    border-style: dashed;
  }
  .issue[draggable='true'] {
    cursor: grab;
  }
  .issue[draggable='true']:active {
    cursor: grabbing;
  }
  .grip {
    position: absolute;
    left: 5px;
    top: 11px;
    width: 25px;
    height: 29px;
    display: grid;
    place-items: center;
    --icon: 15px;
    color: #798aa1;
    border-radius: 6px;
  }
  .grip.lock {
    cursor: help;
    --icon: 13px;
    color: var(--gold);
  }
  .handle {
    pointer-events: none;
  }
  .moves {
    position: absolute;
    top: 11px;
    right: 43px;
    display: grid;
    place-items: center;
    width: 28px;
    height: 29px;
    --icon: 16px;
    border-radius: 6px;
    opacity: 0;
    transition: opacity 0.15s;
  }
  article:hover .moves,
  .moves:focus-within {
    opacity: 1;
  }
  @media (hover: none) {
    .moves {
      opacity: 1;
    }
  }
  .moves:hover,
  .moves:focus-within {
    color: var(--blue);
    background: #253446;
  }
  .moves select {
    position: absolute;
    inset: 0;
    opacity: 0;
  }
  .identifier {
    margin-left: 17px;
  }
  .run-meta {
    display: grid;
    gap: 5px;
  }
  .run-meta progress {
    width: 100%;
    height: 5px;
    accent-color: var(--blue);
  }
  .reason {
    color: #f4b6be;
  }
  @media (prefers-reduced-motion: no-preference) {
    article {
      animation: land 0.2s ease-out;
    }
    @keyframes land {
      from {
        opacity: 0.5;
        translate: 0 5px;
      }
    }
  }
  .column {
    min-width: 186px;
    max-width: 330px;
    flex: 1;
    scroll-snap-align: start;
  }
  .column-title {
    font-size: 13px;
    font-weight: 550;
    margin: 8px 4px 16px;
  }
  i {
    border-radius: 50%;
    display: inline-grid;
    place-items: center;
    width: 13px;
    height: 13px;
    border: 2px solid var(--tone);
    background: color-mix(in srgb, var(--tone) 12%, transparent);
    flex: none;
  }
  .done {
    background: var(--tone);
    color: #08261f;
    --icon: 10px;
  }
  .indicator {
    color: var(--muted);
    gap: 6px;
    font-size: 12px;
  }
  .indicator i {
    width: 9px;
    height: 9px;
  }
  article {
    border: 1px solid var(--line);
    border-radius: 12px;
    background: var(--surface);
    margin-bottom: 11px;
    overflow: hidden;
  }
  article:hover {
    border-color: #3c5066;
  }
  article button {
    width: 100%;
    text-align: left;
    border-radius: 0;
    --icon: 14px;
  }
  .issue,
  .child {
    display: grid;
    grid-template-columns: 100%;
    padding: 13px 15px;
    gap: 10px;
  }
  strong {
    font-weight: 500;
    line-height: 1.55;
    overflow-wrap: anywhere;
  }
  .meta,
  .sub {
    color: var(--muted);
    font-size: 12px;
    gap: 6px;
  }
  .meta {
    margin-top: 5px;
  }
  .meta :global(.high) {
    color: var(--gold);
  }
  .sub:disabled {
    opacity: 1;
  }
  .sub,
  .child,
  .vacant {
    border-top: 1px solid var(--line);
    padding: 11px 14px;
  }
  .child {
    background: #0d131c;
    font-size: 13px;
  }
  .vacant {
    text-align: center;
    border: 1px dashed var(--line);
    border-radius: 12px;
    font-size: 12px;
    color: var(--muted);
  }
</style>
