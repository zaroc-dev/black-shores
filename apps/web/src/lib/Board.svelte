<script lang="ts">
  import Ellipsis from '@lucide/svelte/icons/ellipsis';
  import GripVertical from '@lucide/svelte/icons/grip-vertical';
  import LockKeyhole from '@lucide/svelte/icons/lock-keyhole';
  import Plus from '@lucide/svelte/icons/plus';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import GitBranch from '@lucide/svelte/icons/git-branch';
  import SlidersHorizontal from '@lucide/svelte/icons/sliders-horizontal';
  import Inbox from '@lucide/svelte/icons/inbox';
  import PanelsTopLeft from '@lucide/svelte/icons/panels-top-left';
  import ChartNoAxesColumn from '@lucide/svelte/icons/chart-no-axes-column';
  import Check from '@lucide/svelte/icons/check';
  import Pencil from '@lucide/svelte/icons/pencil';
  import Trash2 from '@lucide/svelte/icons/trash-2';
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
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Input } from '#lib/components/ui/input/index.ts';
  import { Textarea } from '#lib/components/ui/textarea/index.ts';
  import { Label } from '#lib/components/ui/label/index.ts';
  import { Badge } from '#lib/components/ui/badge/index.ts';
  import * as Card from '#lib/components/ui/card/index.ts';
  import { NativeSelect, NativeSelectOption } from '#lib/components/ui/native-select/index.ts';
  import { Checkbox } from '#lib/components/ui/checkbox/index.ts';
  import ListRow from '#lib/components/ListRow.svelte';
  import PageTabs from '#lib/components/PageTabs.svelte';
  import Notice from '#lib/components/Notice.svelte';
  import { cn } from '#lib/utils.ts';
  import { page, pageTitle } from './styles.ts';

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
  // One tone per stage, in `stages` order, all at the same lightness step of the palette.
  const colors = [
    'var(--color-neutral-400)',
    'var(--color-ocean-300)',
    'var(--color-amber-400)',
    'var(--color-violet-400)',
    'var(--color-red-400)',
    'var(--color-green-400)',
    'var(--color-neutral-500)',
  ];
  const progressBar =
    'h-1 w-full appearance-none overflow-hidden rounded-full bg-muted [&::-moz-progress-bar]:bg-primary [&::-webkit-progress-bar]:bg-muted [&::-webkit-progress-value]:rounded-full [&::-webkit-progress-value]:bg-primary';
  let dragging = $state<Issue>();
  let over = $state<Stage>();
  let before = $state<string>();
  const dot =
    'inline-grid size-2.25 flex-none place-items-center rounded-full border-2 border-(--tone) bg-[color-mix(in_oklab,var(--tone)_12%,transparent)]';
  const insert =
    'relative before:absolute before:inset-x-1 before:-top-1.75 before:z-[1] before:h-0.75 before:rounded-sm before:bg-primary before:shadow-[0_0_10px_var(--color-ocean-500)]';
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
  <span class="inline-flex items-center gap-1.5 text-xs text-muted-foreground">
    <i class={dot} style:--tone={colors[stages.indexOf(i.state)]}></i>{i.state}
  </span>
{/snippet}
{#snippet card(i: Issue)}
  {@const kids = children(i)}
  {@const visible = filtering && !matches(i) ? kids.filter(matches) : kids}
  {@const open = (filtering && !matches(i) && visible.length > 0) || !!expanded[i.key]}
  {@const peers = roots.filter((c) => c.state === i.state)}
  {@const frozen = ui.archived(i.key)}
  <article
    class={cn(
      'group/card relative mb-3 overflow-hidden rounded-xl border bg-card transition-[border-color,opacity,box-shadow] duration-200 hover:border-neutral-600 motion-safe:animate-in motion-safe:fade-in-50 motion-safe:slide-in-from-bottom-1',
      dragging === i && 'border-dashed opacity-40',
    )}
  >
    {#if locked(i)}
      <span
        class="absolute top-3 left-1.5 grid h-7 w-6 cursor-help place-items-center rounded-md text-warning [--icon:13px]"
        title={(i.agent || 'Worker') + ' is working · Stop the run to move this issue'}
      >
        <LockKeyhole />
      </span>
    {:else}
      <span
        class="pointer-events-none absolute top-3 left-1.5 grid h-7 w-6 place-items-center rounded-md text-muted-foreground [--icon:15px]"
      >
        <GripVertical />
      </span>
      <label
        class="absolute top-3 right-11 grid h-7 w-7 place-items-center rounded-md opacity-0 transition-opacity group-hover/card:opacity-100 focus-within:bg-muted focus-within:text-primary focus-within:opacity-100 hover:bg-muted hover:text-primary [--icon:16px] pointer-coarse:opacity-100"
        title="Move issue"
      >
        <Ellipsis />
        <select
          class="absolute inset-0 cursor-pointer opacity-0"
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
      class="issue grid w-full cursor-pointer gap-2.5 px-4 py-3.5 text-left [--icon:14px] data-[drag=true]:cursor-grab data-[drag=true]:active:cursor-grabbing"
      aria-describedby={locked(i) ? 'run-lock' : undefined}
      draggable={!locked(i) && !ui.busy && !frozen}
      data-drag={!locked(i) && !ui.busy && !frozen}
      ondragstart={(e) => start(e, i)}
      ondragend={finish}
      onclick={() => ui.review(i.key)}
    >
      <span class="flex items-center gap-2">
        <small class="ml-4 text-xs text-muted-foreground">
          {i.key}
        </small>{#if ui.pending.some((d) => d.key === i.key)}<Inbox
            class="size-3.5 text-primary"
          />{/if}<span class="ml-auto">
          <Avatar name={i.agent} />
        </span>
      </span>
      <strong class="leading-normal font-medium [overflow-wrap:anywhere]">{i.title}</strong>
      {#if i.activeRun}
        <span class="grid gap-1.5">
          <span class="flex items-center text-xs text-muted-foreground">
            <small>{i.run?.message || 'Running fixture…'}</small>
            <small class="ml-auto">{i.run?.progress ?? 0}%</small>
          </span>
          <progress class={progressBar} value={i.run?.progress ?? 0} max="100"></progress>
        </span>
      {/if}
      <span class="mt-1 flex items-center gap-1.5 text-xs text-muted-foreground">
        <ChartNoAxesColumn
          class={i.priority === 'High' || i.priority === 'Urgent' ? 'text-warning' : ''}
        />{i.priority}
        {#if i.artifact}<span class="ml-auto flex items-center gap-1.5">
            <PanelsTopLeft />v{i.revisions.length}
          </span>{/if}
      </span>
      {#if ui.openPrerequisites(i).length}
        <small class="text-xs text-red-300">Waiting on {ui.openPrerequisites(i).length}</small>
      {/if}
    </button>
    {#if kids.length}
      <button
        class="flex w-full cursor-pointer items-center gap-1.5 border-t px-3.5 py-2.5 text-left text-xs text-muted-foreground [--icon:14px] hover:text-foreground disabled:cursor-default"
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
            <button
              class="child grid w-full cursor-pointer gap-2.5 border-t bg-neutral-950/60 px-3.5 py-2.5 text-left text-[13px] [--icon:14px] hover:bg-muted/40"
              onclick={() => ui.review(child.key)}
            >
              <span class="flex items-center gap-2">
                <small class="text-xs text-muted-foreground">{child.key}</small><span class="ml-auto">
                  <Avatar name={child.agent} />
                </span>
              </span>
              {child.title}
              <span class="flex items-center gap-2">
                {@render state(child)}{#if ui.pending.some((d) => d.key === child.key)}<Inbox
                    class="text-primary"
                  />{/if}
              </span>
              {#if child.blockedReason}
                <small class="text-xs text-red-300">{child.blockedReason}</small>
              {/if}
            </button>
          {/each}
        </div>
      {/if}
    {/if}
  </article>
{/snippet}
<section class={page}>
  <div class="mb-2 flex flex-wrap items-center gap-2.5">
    {#if all}<h1 class={pageTitle}>My issues</h1>{:else}
      <div
        class="relative flex items-center gap-3 rounded-lg px-1 focus-within:outline-2 focus-within:outline-ring"
      >
        <span class="size-3.5 rotate-45 rounded-[4px] bg-primary"></span>
        <h1 class={pageTitle}>{project.name}</h1>
        <ChevronDown class="text-muted-foreground" />
        <select
          class="absolute inset-0 cursor-pointer opacity-0"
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
    <Button
      size="lg"
      class="ml-auto"
      disabled={ui.busy || archived || !ui.activeProjects.length}
      onclick={create}
    >
      <Plus />New issue
    </Button>
  </div>
  {#if archived}
    <Card.Root class="my-3 flex-row flex-wrap items-center gap-3 px-4 py-3" role="note">
      <span class="min-w-0 flex-1 text-muted-foreground">
        This project is archived. Its issues, revisions and history are kept; restore it to make changes.
      </span>
      <Button variant="outline" disabled={ui.busy} onclick={() => void ui.restoreProject(project)}>
        Restore project
      </Button>
    </Card.Root>
  {/if}
  {#if !all}
    <PageTabs
      items={['Board', 'List', 'Epics', 'Artifacts', 'Activity', 'Knowledge', 'Settings']}
      active={tab}
      onselect={(t) => {
        clear();
        ui.go('Project', project.key, t);
      }}
    />
  {/if}
  {#if tab === 'Board' || tab === 'List'}
    <div class="relative z-[1] my-5 flex flex-wrap items-center gap-2.5">
      <Input
        type="search"
        class="h-8 max-w-65 min-w-35 flex-1"
        placeholder="Search issues…"
        aria-label="Search issues"
        bind:value={query}
      />
      <Button variant="outline" aria-expanded={filters} onclick={() => (filters = !filters)}>
        <SlidersHorizontal />Filters
      </Button>
      {#if filters}
        <NativeSelect aria-label="Assignee" class="max-w-[47%] sm:max-w-none" bind:value={agent}>
          <NativeSelectOption value="">
            All assignees
          </NativeSelectOption>{#each ui.data.agents as a}<NativeSelectOption>
              {a.name}
            </NativeSelectOption>{/each}
        </NativeSelect>
        <NativeSelect aria-label="Priority" class="max-w-[47%] sm:max-w-none" bind:value={priority}>
          <NativeSelectOption value="">
            All priorities
          </NativeSelectOption>{#each priorities as p}<NativeSelectOption>{p}</NativeSelectOption>{/each}
        </NativeSelect>
        <NativeSelect aria-label="Status" class="max-w-[47%] sm:max-w-none" bind:value={status}>
          <NativeSelectOption value="">
            All statuses
          </NativeSelectOption>{#each stages as s}<NativeSelectOption>{s}</NativeSelectOption>{/each}
        </NativeSelect>
        <NativeSelect aria-label="Epic" class="max-w-[47%] sm:max-w-none" bind:value={epic}>
          <NativeSelectOption value="">
            All epics
          </NativeSelectOption>{#each epicChoices as e (e.id)}<NativeSelectOption value={e.id}>
              {e.title}
            </NativeSelectOption>{/each}
        </NativeSelect>
      {/if}
      {#if filtering}<Button variant="link" onclick={clear}>Clear</Button>{/if}
    </div>
    {#if tab === 'Board'}
      <span hidden id="run-lock">Stop the active run before moving this issue.</span>
      <div
        class={cn(
          '-mt-6 flex gap-4 overflow-x-auto px-0.5 pt-10 pb-4.5 select-none',
          !dragging && 'max-[899px]:snap-x max-[899px]:snap-proximity',
        )}
      >
        {#each stages as s, index}
          {@const group = roots.filter((i) => i.state === s)}
          {#if group.length || (!filtering && s !== 'Blocked' && s !== 'Cancelled')}
            {@const option = dragging ? ui.moveOption(dragging, s) : undefined}
            {@const target = over === s}
            {@const invalid = target && !!option?.error}
            <section
              class={cn(
                'relative min-h-[min(390px,52vh)] max-w-82 min-w-46 flex-1 snap-start rounded-xl transition-[background,box-shadow] duration-150',
                target &&
                  (invalid
                    ? 'bg-red-400/5 shadow-[0_0_0_4px_color-mix(in_oklab,var(--color-red-400)_6%,transparent)]'
                    : 'bg-primary/5 shadow-[0_0_0_4px_color-mix(in_oklab,var(--primary)_6%,transparent)]'),
              )}
              aria-label={s}
              ondragover={(e) => hover(e, s)}
              ondrop={(e) => drop(e, s)}
              ondragleave={(e) => {
                if (!e.currentTarget.contains(e.relatedTarget as Node)) over = undefined;
              }}
            >
              {#if dragging && option}
                <small
                  class={cn(
                    'pointer-events-none absolute inset-x-0 bottom-full text-xs leading-snug opacity-0',
                    (target || !!option.action) && 'opacity-100',
                    invalid ? 'text-red-300' : target ? 'text-primary' : 'text-muted-foreground',
                  )}
                >
                  {option.action || option.error}
                </small>
              {/if}
              <div class="mx-1 mt-2 mb-4 flex items-center gap-2.5 text-[13px] font-semibold">
                <i
                  class={cn(
                    dot,
                    'size-3.25',
                    s === 'Done' && 'bg-(--tone) text-green-950 [--icon:10px]',
                  )}
                  style:--tone={colors[index]}
                >
                  {#if s === 'Done'}<Check />{/if}
                </i>{s}<small class="text-xs font-normal text-muted-foreground">{group.length}</small>
              </div>
              {#each group as i (i.key)}
                <div
                  animate:flip={{ duration }}
                  data-card={i.key}
                  class={cn(target && before === i.key && !!option?.action && insert)}
                >
                  {@render card(i)}
                </div>
              {:else}<div
                  class="rounded-xl border border-dashed px-3.5 py-2.5 text-center text-xs text-muted-foreground"
                >
                  No issues
                </div>{/each}
              <div class={cn(target && !before && !!option?.action && insert)}></div>
            </section>
          {/if}
        {/each}
      </div>
      {#if !roots.length}<p class="text-muted-foreground">No matching issues.</p>{/if}
    {:else}
      {#each issues.filter(matches) as i}
        <ListRow onclick={() => ui.review(i.key)}>
          <small>{i.key}</small>{#if i.parent}<GitBranch class="text-muted-foreground" />{/if}<b
            class="min-w-0 flex-1 font-medium"
          >
            {i.title}
          </b>{@render state(i)}<Avatar name={i.agent} />
        </ListRow>
      {:else}<p class="my-3 text-muted-foreground">No matching issues.</p>{/each}
    {/if}
  {:else if tab === 'Epics'}
    <Button
      variant="outline"
      class="mb-2"
      disabled={ui.busy || archived}
      onclick={() => {
        ui.item = '';
        ui.drawer = 'New epic';
      }}
    >
      <Plus />New epic
    </Button>
    {#each project.epics as e (e.id)}
      {@const group = issues.filter((i) => i.epicId === e.id && !i.parent)}
      <div class="flex items-center gap-1.5">
        <ListRow
          class="flex-1"
          onclick={() => {
            ui.go('Project', project.key, 'Board');
            epic = e.id;
            filters = true;
          }}
        >
          {e.title}<small class="ml-auto">
            {group.filter((i) => i.state === 'Done').length}/{group.length} complete
          </small><ChevronRight class="text-muted-foreground" />
        </ListRow>
        <Button
          variant="ghost"
          size="icon"
          aria-label={'Rename ' + e.title}
          title="Rename epic"
          disabled={ui.busy || archived}
          onclick={() => {
            ui.epicTarget = e.id;
            ui.drawer = 'Edit epic';
          }}
        >
          <Pencil />
        </Button>
        <Button
          variant="ghost"
          size="icon"
          aria-label={'Delete ' + e.title}
          title={group.length ? 'Move its issues out before deleting' : 'Delete empty epic'}
          disabled={ui.busy || archived}
          onclick={() => void ui.deleteEpic(e)}
        >
          <Trash2 />
        </Button>
      </div>
    {:else}<p class="my-3 text-muted-foreground">No epics yet.</p>{/each}
  {:else if tab === 'Activity'}
    {#each issues as i}{#each i.events as event}<ListRow onclick={() => ui.review(i.key)}>
          <small>{i.key}</small>{event}
        </ListRow>{/each}{/each}
  {:else if tab === 'Artifacts'}<Gallery {ui} project={project.key} />
  {:else if tab === 'Knowledge'}{#key project.key}<Directory {ui} scoped />{/key}
  {:else}
    <Card.Root class="mt-3 max-w-190 gap-4 px-5">
      <form
        class="flex flex-col gap-4"
        onsubmit={(e) => {
          e.preventDefault();
          void saveDetails();
        }}
      >
        <h2 class="text-[19px]">Project details</h2>
        <div class="grid gap-2">
          <Label for="project-name">Project name</Label>
          <Input id="project-name" required disabled={ui.busy || archived} bind:value={projectName} />
        </div>
        <div class="grid gap-2">
          <Label for="project-about">Project description</Label>
          <Textarea id="project-about" disabled={ui.busy || archived} bind:value={projectAbout} />
        </div>
        <small class="text-xs text-muted-foreground">
          Key {project.key} · used in issue identifiers and cannot be changed.
        </small>
        {#if detailsNote}<Notice>{detailsNote}</Notice>{/if}
        <div class="flex flex-wrap items-center gap-2.5">
          <Button
            type="submit"
            disabled={ui.busy ||
              archived ||
              !projectName.trim() ||
              (projectName.trim() === project.name && projectAbout === project.about)}
          >
            Save project
          </Button>
          {#if archived}
            <Button
              variant="outline"
              class="ml-auto"
              disabled={ui.busy}
              onclick={() => void ui.restoreProject(project)}
            >
              Restore project
            </Button>
          {:else}
            <Button
              variant="outline"
              class="ml-auto"
              disabled={ui.busy}
              onclick={() => void ui.archiveProject(project)}
            >
              Archive project
            </Button>
          {/if}
        </div>
        <small class="text-xs text-muted-foreground">
          Archiving hides the project from navigation and blocks new work. Issues, revisions,
          conversations and decisions are kept, and it can be restored.
        </small>
      </form>
    </Card.Root>
    <Card.Root class="mt-3 max-w-190 gap-4 px-5">
      <h2 class="text-[19px]">Project permissions</h2>
      {#if ui.isHttp}
        <!-- No server endpoint stores these policies yet; never present local toggles as saved. -->
        <p class="text-muted-foreground">
          Issue intake, mention requests and delivery workflow are not available from the local API yet.
          Delivery stays manual: accepting a revision never triggers delivery.
        </p>
      {:else}
        <p class="text-muted-foreground">These controls only change the local simulation.</p>
        <Label class="font-normal">
          <Checkbox bind:checked={project.intake} />Import issues assigned to the agent account
        </Label>
        <Label class="font-normal">
          <Checkbox bind:checked={project.mentions} />Allow authorized mentions to request intake
        </Label>
        <div class="grid gap-2">
          <Label for="delivery">Delivery workflow</Label>
          <NativeSelect id="delivery" class="w-full" bind:value={project.delivery}>
            <NativeSelectOption>Manual review</NativeSelectOption><NativeSelectOption>
              Open PR after checks
            </NativeSelectOption><NativeSelectOption>Approve merge separately</NativeSelectOption>
          </NativeSelect>
        </div>
        <small class="text-xs text-muted-foreground">
          Accepting a revision never triggers delivery.
        </small>
      {/if}
    </Card.Root>
  {/if}
</section>
