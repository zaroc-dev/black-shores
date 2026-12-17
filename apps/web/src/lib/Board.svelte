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
  import RefreshCw from '@lucide/svelte/icons/refresh-cw';
  import { priorities, stages, type Issue, type PolicyEffect, type Stage } from './fixtures';
  import { flip } from 'svelte/animate';
  import { slide } from 'svelte/transition';
  import { prefersReducedMotion } from 'svelte/motion';
  import { locked } from './boardMoves';
  import { newIdempotencyKey } from './dataSource';
  import type { Workspace } from './workspace.svelte';
  import Avatar from './Avatar.svelte';
  import Gallery from './Gallery.svelte';
  import Directory from './Directory.svelte';
  import ProjectForgeSettings from './ProjectForgeSettings.svelte';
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

  const policyRuleMeta: { key: string; label: string; hint: string }[] = [
    { key: 'propose_issue', label: 'Propose issues', hint: 'Draft backlog proposals.' },
    {
      key: 'start_self_proposed',
      label: 'Start self-proposed work',
      hint: 'Begin work on self-proposed issues.',
    },
    { key: 'run_authorized', label: 'Run authorized work', hint: 'Execute assigned authorized issues.' },
    {
      key: 'create_agent',
      label: 'Create specialist identities',
      hint: 'Coordinator-only; specialists never escalate.',
    },
    { key: 'change_lead_roster', label: 'Change lead roster', hint: 'Coordinator-only roster updates.' },
    {
      key: 'message_specialist',
      label: 'Direct specialist messaging',
      hint: 'ACL-checked peer messages on shared issues.',
    },
    { key: 'new_provider', label: 'New model provider', hint: 'Use an unapproved model provider.' },
    { key: 'wake_host', label: 'Wake remote host', hint: 'Power on or wake a worker host.' },
    { key: 'api_spend', label: 'Paid API spend', hint: 'Incur metered external API charges.' },
    { key: 'push', label: 'Git push', hint: 'Push commits to a remote repository.' },
    { key: 'create_pr', label: 'Create pull request', hint: 'Open a pull request on the forge.' },
    { key: 'merge', label: 'Merge pull request', hint: 'Merge changes to a target branch.' },
    {
      key: 'publish',
      label: 'Publish package or release',
      hint: 'Publish an external package or artifact.',
    },
    {
      key: 'deploy',
      label: 'Deploy to environment',
      hint: 'Roll out changes to staging or production.',
    },
    {
      key: 'vault_write',
      label: 'Write credentials vault',
      hint: 'Mutate stored secrets or vault entries.',
    },
  ];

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
  const compactList = $derived(tab === 'List');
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
  const policyForm = newIdempotencyKey();
  let policyDraft = $state<Record<string, PolicyEffect>>({});
  let policyBase = $state({ key: '', policyVersion: 0, projectVersion: 0 });
  const policyDirty = $derived(
    policyRuleMeta.some(
      (r) => (policyDraft[r.key] ?? 'deny') !== (project.policy?.rules?.[r.key] ?? 'deny'),
    ),
  );
  $effect(() => {
    const pv = project.policy?.version ?? 0;
    if (policyBase.key !== project.key || policyBase.policyVersion !== pv) {
      const next: Record<string, PolicyEffect> = {};
      for (const r of policyRuleMeta) {
        next[r.key] = project.policy?.rules?.[r.key] ?? 'deny';
      }
      policyDraft = next;
      policyBase = { key: project.key, policyVersion: pv, projectVersion: project.version };
    }
  });
  async function savePolicy() {
    if (!ui.isHttp || archived || !policyDirty) return;
    await ui.updateProjectPolicy(project, { ...policyDraft }, project.version, policyForm);
  }
  $effect(() => {
    if (ui.isHttp && !all && tab === 'Activity' && project.key) {
      void ui.loadEvents(project.key);
    }
  });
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
  // Board and list share one grouping: a parent whose children alone match the filter stays for
  // context and reveals those children; otherwise the owner's expansion choice applies.
  type Shown = { kids: Issue[]; visible: Issue[]; forced: boolean; open: boolean };
  function shown(i: Issue): Shown {
    const kids = children(i);
    const forced = filtering && !matches(i);
    const visible = forced ? kids.filter(matches) : kids;
    return { kids, visible, forced, open: (forced && visible.length > 0) || !!expanded[i.key] };
  }

  // Keyboard navigation between visible issues. Only issue buttons handle these keys, so inputs,
  // filters and move menus keep theirs; modified presses stay with the browser.
  const navKeys = 'ArrowUp ArrowDown ArrowLeft ArrowRight Home End';
  let navRoot = $state<HTMLElement>();
  let columnsEl = $state<HTMLElement>();
  // A collapsing group keeps its rows in the DOM while it slides out; skip those.
  const navItems = (root: ParentNode | undefined) =>
    Array.from(root?.querySelectorAll<HTMLElement>('[data-nav]') ?? []).filter((el) => {
      const parent = el.dataset.parent && issues.find((i) => i.key === el.dataset.parent);
      if (!parent) return true;
      const g = shown(parent);
      return g.open && g.visible.some((c) => c.key === el.dataset.nav);
    });
  const findNav = (key: string) =>
    navItems(navRoot).find((el) => el.dataset.nav === key && el.isConnected);

  function navigate(e: KeyboardEvent) {
    if (e.defaultPrevented || e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || e.isComposing) return;
    if (!navKeys.split(' ').includes(e.key)) return;
    e.preventDefault();
    const current = e.currentTarget as HTMLElement;
    const items = navItems(navRoot);
    const step = e.key === 'ArrowDown' || e.key === 'ArrowRight' ? 1 : -1;
    let next: HTMLElement | undefined;
    if (e.key === 'Home') next = items[0];
    else if (e.key === 'End') next = items.at(-1);
    else if (tab === 'List') {
      if (e.key === 'ArrowUp' || e.key === 'ArrowDown') next = items[items.indexOf(current) + step];
      else next = tree(current, step);
    } else {
      const column = current.closest('[data-column]');
      const inColumn = navItems(column ?? undefined);
      const index = inColumn.indexOf(current);
      if (e.key === 'ArrowUp' || e.key === 'ArrowDown') next = inColumn[index + step];
      else {
        const columns = Array.from(navRoot?.querySelectorAll('[data-column]') ?? []);
        for (let c = columns.indexOf(column!) + step; c >= 0 && c < columns.length; c += step) {
          const target = navItems(columns[c]);
          if (target.length) {
            next = target[Math.min(index, target.length - 1)];
            break;
          }
        }
      }
    }
    next?.focus();
  }

  // In the list, Right expands a parent (or enters its first child) and Left collapses it or
  // returns from a child to its parent, like a tree.
  function tree(current: HTMLElement, step: number) {
    const parent = current.dataset.parent;
    if (parent) return step < 0 ? findNav(parent) : undefined;
    const issue = issues.find((i) => i.key === current.dataset.nav);
    if (!issue) return;
    const g = shown(issue);
    if (!g.kids.length) return;
    if (step > 0 && g.open) return g.visible[0] && findNav(g.visible[0].key);
    if (!g.forced) expanded[issue.key] = step > 0;
  }

  // Review opens over the board. Remember which issue opened it and where the board was, so
  // closing review returns to the same issue and scroll position, expansion included.
  let origin: { key: string; top: number; left: number } | undefined;
  function openIssue(key: string) {
    origin = {
      key,
      top: navRoot?.closest('main')?.scrollTop ?? 0,
      left: columnsEl?.scrollLeft ?? 0,
    };
    ui.review(key);
  }
  $effect(() => {
    if (!ui.drawer && origin) void restore(origin);
  });
  async function restore(from: NonNullable<typeof origin>) {
    origin = undefined;
    // The dialog hands focus back when its exit transition ends; wait for that first.
    for (let n = 0; n < 90 && document.querySelector('[role="dialog"]'); n++)
      await new Promise(requestAnimationFrame);
    const el = findNav(from.key);
    if (ui.drawer || !el) return;
    const active = document.activeElement;
    // Never take focus from something the owner chose meanwhile.
    if (active && active !== document.body && active !== el) return;
    const main = navRoot?.closest('main');
    if (main) main.scrollTop = from.top;
    if (columnsEl) columnsEl.scrollLeft = from.left;
    el.focus({ preventScroll: true });
    el.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }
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

  // Reordering is within one project's column; My issues lists several projects together.
  const projectOf = (i: Issue) => i.key.slice(0, i.key.lastIndexOf('-'));
  const peersOf = (i: Issue) =>
    roots.filter((c) => c.state === i.state && projectOf(c) === projectOf(i));

  function choose(i: Issue, select: HTMLSelectElement) {
    const value = select.value;
    select.value = '';
    const peers = peersOf(i);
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
{#snippet menu(i: Issue, cls: string)}
  {@const peers = peersOf(i)}
  {@const frozen = ui.archived(i.key)}
  <label
    class={cn(
      'grid h-7 w-7 flex-none place-items-center rounded-md focus-within:bg-muted focus-within:text-primary focus-within:opacity-100 hover:bg-muted hover:text-primary [--icon:16px] pointer-coarse:opacity-100',
      cls,
    )}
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
{/snippet}
{#snippet toggle(i: Issue, g: Shown, cls: string)}
  <button
    class={cn(
      'flex cursor-pointer items-center gap-1.5 text-left text-xs text-muted-foreground [--icon:14px] hover:text-foreground disabled:cursor-default',
      cls,
    )}
    disabled={g.forced}
    aria-expanded={g.open}
    onclick={() => (expanded[i.key] = !g.open)}
  >
    {#if g.open}<ChevronDown />{:else}<ChevronRight />{/if}<GitBranch />{g.kids.filter(
      (c) => c.state === 'Done',
    ).length}/{g.kids.length}<span class={compactList ? 'max-sm:sr-only' : ''}>subissues</span>
    {#if filtering}<small>{g.kids.filter(matches).length} matched</small>{/if}
  </button>
{/snippet}
{#snippet child(c: Issue, cls: string)}
  <button
    class={cn(
      'child w-full cursor-pointer border-t bg-neutral-950/60 text-left text-[13px] [--icon:14px] hover:bg-muted/40',
      cls,
    )}
    data-nav={c.key}
    data-parent={c.parent}
    aria-keyshortcuts={navKeys}
    aria-describedby="issue-keys"
    onkeydown={navigate}
    onclick={() => openIssue(c.key)}
  >
    {#if compactList}
      <small class="w-15 flex-none text-xs text-muted-foreground">{c.key}</small>
      <span class="min-w-0 flex-1 truncate">{c.title}</span>
      {#if c.blockedReason}<small
          class="hidden max-w-[30%] truncate text-xs text-red-300 md:inline"
          title={c.blockedReason}
        >
          {c.blockedReason}
        </small>{/if}
      {@render state(c)}{#if ui.pending.some((d) => d.key === c.key)}<Inbox class="text-primary" />{/if}
      <Avatar name={c.agent} />
    {:else}
      <span class="flex items-center gap-2">
        <small class="text-xs text-muted-foreground">{c.key}</small><span class="ml-auto">
          <Avatar name={c.agent} />
        </span>
      </span>
      {c.title}
      <span class="flex items-center gap-2">
        {@render state(c)}{#if ui.pending.some((d) => d.key === c.key)}<Inbox
            class="text-primary"
          />{/if}
      </span>
      {#if c.blockedReason}
        <small class="text-xs text-red-300">{c.blockedReason}</small>
      {/if}
    {/if}
  </button>
{/snippet}
{#snippet card(i: Issue)}
  {@const g = shown(i)}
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
      {@render menu(
        i,
        'absolute top-3 right-11 opacity-0 transition-opacity group-hover/card:opacity-100',
      )}
    {/if}
    <button
      class="issue grid w-full cursor-pointer gap-2.5 px-4 py-3.5 text-left [--icon:14px] data-[drag=true]:cursor-grab data-[drag=true]:active:cursor-grabbing"
      aria-describedby={locked(i) ? 'run-lock issue-keys' : 'issue-keys'}
      aria-keyshortcuts={navKeys}
      data-nav={i.key}
      draggable={!locked(i) && !ui.busy && !frozen}
      data-drag={!locked(i) && !ui.busy && !frozen}
      ondragstart={(e) => start(e, i)}
      ondragend={finish}
      onkeydown={navigate}
      onclick={() => openIssue(i.key)}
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
    {#if g.kids.length}
      {@render toggle(i, g, 'w-full border-t px-3.5 py-2.5')}
      {#if g.open}
        <div transition:slide={{ duration }}>
          {#each g.visible as c (c.key)}
            {@render child(c, 'grid gap-2.5 px-3.5 py-2.5')}
          {/each}
        </div>
      {/if}
    {/if}
  </article>
{/snippet}
{#snippet row(i: Issue)}
  {@const g = shown(i)}
  <div>
    <div class="group/row flex items-center gap-1 pr-1.5 hover:bg-muted/30">
      <button
        class="issue flex min-w-0 flex-1 cursor-pointer items-center gap-2.5 py-2 pl-3 text-left text-sm [--icon:14px]"
        aria-describedby={locked(i) ? 'run-lock issue-keys' : 'issue-keys'}
        aria-keyshortcuts={navKeys}
        data-nav={i.key}
        onkeydown={navigate}
        onclick={() => openIssue(i.key)}
      >
        <small class="w-15 flex-none text-xs text-muted-foreground">{i.key}</small>
        <span class="min-w-0 flex-1 truncate font-medium">{i.title}</span>
        {#if ui.openPrerequisites(i).length}<small class="flex-none text-xs text-red-300">
            Waiting on {ui.openPrerequisites(i).length}
          </small>{/if}
        {#if i.activeRun}<small class="flex-none text-xs text-muted-foreground">
            {i.run?.progress ?? 0}%
          </small>{/if}
        {#if ui.pending.some((d) => d.key === i.key)}<Inbox class="flex-none text-primary" />{/if}
        {#if i.artifact}<span
            class="hidden flex-none items-center gap-1 text-xs text-muted-foreground sm:flex"
          >
            <PanelsTopLeft />v{i.revisions.length}
          </span>{/if}
        <span class="hidden w-18 flex-none items-center gap-1 text-xs text-muted-foreground sm:flex">
          <ChartNoAxesColumn
            class={i.priority === 'High' || i.priority === 'Urgent' ? 'text-warning' : ''}
          />{i.priority}
        </span>
        <Avatar name={i.agent} />
      </button>
      {#if g.kids.length}{@render toggle(i, g, 'flex-none rounded-md px-1.5 py-1')}{/if}
      {#if locked(i)}
        <span
          class="grid h-7 w-7 flex-none cursor-help place-items-center text-warning [--icon:13px]"
          title={(i.agent || 'Worker') + ' is working · Stop the run to move this issue'}
        >
          <LockKeyhole />
        </span>
      {:else}
        {@render menu(i, 'relative text-muted-foreground opacity-60 group-hover/row:opacity-100')}
      {/if}
    </div>
    {#if g.open}
      <div transition:slide={{ duration }}>
        {#each g.visible as c (c.key)}
          {@render child(c, 'flex items-center gap-2.5 py-1.5 pr-3 pl-9')}
        {/each}
      </div>
    {/if}
  </div>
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
    <span hidden id="run-lock">Stop the active run before moving this issue.</span>
    <span hidden id="issue-keys">
      {tab === 'Board'
        ? 'Arrow keys move between issues and columns. Home and End go to the first and last issue.'
        : 'Up and down arrows move between issues. Right and left expand or collapse subissues. Home and End go to the first and last issue.'}
    </span>
    <div bind:this={navRoot} class="contents">
      {#if tab === 'Board'}
        <div
          bind:this={columnsEl}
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
                data-column={s}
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
        <!-- The compact list renders the board's groups, expansion and move actions as rows. -->
        {#each stages as s, index}
          {@const group = roots.filter((i) => i.state === s)}
          {#if group.length}
            <section class="mb-4" aria-label={s}>
              <h2 class="mx-1 mb-1.5 flex items-center gap-2.5 text-[13px] font-semibold">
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
              </h2>
              <div class="overflow-hidden rounded-xl border bg-card">
                {#each group as i (i.key)}
                  <div class="border-t first:border-t-0" animate:flip={{ duration }}>
                    {@render row(i)}
                  </div>
                {/each}
              </div>
            </section>
          {/if}
        {/each}
        {#if !roots.length}<p class="my-3 text-muted-foreground">No matching issues.</p>{/if}
      {/if}
    </div>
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
    {#if ui.isHttp}
      <div class="mb-2 flex items-center justify-between gap-2">
        <small class="text-xs text-muted-foreground">
          Durable event history for {project.key} · cursor #{ui.eventsNextCursor}
        </small>
        <Button
          variant="outline"
          size="sm"
          disabled={ui.eventsLoading}
          onclick={() => void ui.loadEvents(project.key)}
        >
          <RefreshCw />Refresh
        </Button>
      </div>
      {#each ui.events as ev (ev.seq)}
        <ListRow onclick={() => (ev.issueId ? ui.review(ev.issueId) : undefined)}>
          <small class="font-mono text-xs text-muted-foreground">#{ev.seq}</small>
          <span class="min-w-0 flex-1">
            <strong class="font-medium">{ev.kind}</strong>
            <small class="ml-2 text-muted-foreground">by {ev.actorId}</small>
          </span>
          {#if typeof ev.payload?.action === 'string'}
            <Badge variant="outline">{ev.payload.action}</Badge>
          {/if}
          {#if typeof ev.payload?.status === 'string'}
            <Badge variant="secondary">{ev.payload.status}</Badge>
          {/if}
          {#if typeof ev.payload?.policyVersion === 'number'}
            <Badge variant="outline">policy v{ev.payload.policyVersion}</Badge>
          {/if}
        </ListRow>
      {:else}
        <p class="my-3 text-muted-foreground">
          {ui.eventsLoading
            ? 'Loading event history…'
            : 'No durable events recorded for this project yet.'}
        </p>
      {/each}
    {:else}
      {#each issues as i}{#each i.events as event}<ListRow onclick={() => ui.review(i.key)}>
            <small>{i.key}</small>{event}
          </ListRow>{/each}{/each}
    {/if}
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
      <div class="flex items-center justify-between gap-2">
        <h2 class="text-[19px]">Project permissions</h2>
        {#if ui.isHttp && project.policy}
          <Badge variant="outline">Policy v{project.policy.version}</Badge>
        {/if}
      </div>
      {#if ui.isHttp}
        <form
          class="flex flex-col gap-3"
          onsubmit={(e) => {
            e.preventDefault();
            void savePolicy();
          }}
        >
          <p class="text-sm text-muted-foreground">
            Per-project authority matrix evaluated at point of use. Accepting a revision never triggers
            merge or delivery, and specialists cannot escalate to coordinator powers.
          </p>
          <div class="grid gap-2.5">
            {#each policyRuleMeta as rule (rule.key)}
              <div class="flex flex-wrap items-center justify-between gap-2 rounded-lg border px-3 py-2">
                <div class="min-w-0 flex-1">
                  <Label for={'policy-' + rule.key} class="text-sm font-medium">{rule.label}</Label>
                  <p class="text-xs text-muted-foreground">{rule.hint}</p>
                </div>
                <NativeSelect
                  id={'policy-' + rule.key}
                  aria-label={rule.label}
                  class="w-32"
                  disabled={ui.busy || archived}
                  bind:value={policyDraft[rule.key]}
                >
                  <NativeSelectOption value="allow">Allow</NativeSelectOption>
                  <NativeSelectOption value="ask">Ask</NativeSelectOption>
                  <NativeSelectOption value="deny">Deny</NativeSelectOption>
                </NativeSelect>
              </div>
            {/each}
          </div>
          <div class="flex items-center gap-2.5 pt-1">
            <Button type="submit" disabled={ui.busy || archived || !policyDirty}>
              Save permissions
            </Button>
            <small class="text-xs text-muted-foreground">
              Every save creates an immutable policy version.
            </small>
          </div>
        </form>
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
    {#if ui.isHttp}
      <ProjectForgeSettings projectKey={project.key} {archived} />
    {/if}
  {/if}
</section>
