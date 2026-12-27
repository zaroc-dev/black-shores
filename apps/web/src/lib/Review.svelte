<script lang="ts">
  import Maximize2 from '@lucide/svelte/icons/maximize-2';
  import Minimize2 from '@lucide/svelte/icons/minimize-2';
  import Plus from '@lucide/svelte/icons/plus';
  import Check from '@lucide/svelte/icons/check';
  import ArrowRight from '@lucide/svelte/icons/arrow-right';
  import Download from '@lucide/svelte/icons/download';
  import Play from '@lucide/svelte/icons/play';
  import Square from '@lucide/svelte/icons/square';
  import Columns2 from '@lucide/svelte/icons/columns-2';
  import MousePointer2 from '@lucide/svelte/icons/mouse-pointer-2';
  import X from '@lucide/svelte/icons/x';
  import { priorities, type Revision } from './fixtures';
  import { diffLines, type DiffLine } from './markdown';
  import type { Workspace } from './workspace.svelte';
  import Evidence from './Evidence.svelte';
  import IssuePlanning, { planningDraft } from './IssuePlanning.svelte';
  import { untrack } from 'svelte';
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Badge } from '#lib/components/ui/badge/index.ts';
  import { Label } from '#lib/components/ui/label/index.ts';
  import { Textarea } from '#lib/components/ui/textarea/index.ts';
  import { Progress } from '#lib/components/ui/progress/index.ts';
  import * as Card from '#lib/components/ui/card/index.ts';
  import { NativeSelect, NativeSelectOption } from '#lib/components/ui/native-select/index.ts';
  import ListRow from '#lib/components/ListRow.svelte';
  import ServerSelect from '#lib/components/ServerSelect.svelte';
  import PageTabs from '#lib/components/PageTabs.svelte';
  import Notice from '#lib/components/Notice.svelte';
  import { cn } from '#lib/utils.ts';

  let { ui }: { ui: Workspace } = $props();
  const i = $derived(ui.findOptional(ui.item));
  const rev = $derived(i?.revisions[ui.selected]);
  const latest = $derived(
    Boolean(i && i.revisions.length > 0 && ui.selected === i.revisions.length - 1),
  );
  const children = $derived(i ? ui.data.issues.filter((c) => c.parent === i.key) : []);
  const decision = $derived(i ? ui.pending.find((d) => d.key === i.key) : undefined);
  const blockingDecision = $derived(
    i ? ui.pending.find((d) => !d.readOnly && d.key === i.key) : undefined,
  );
  // An archived project rejects planning and anything that starts work. Feedback, accept, reject
  // and completion on retained evidence stay available.
  const archived = $derived(i ? ui.archived(i.key) : false);
  const waitingOn = $derived(i ? ui.openPrerequisites(i) : []);
  // A leased run (fake or real adapter), as opposed to the in-process fixture demo.
  const leased = $derived(ui.isHttp && i?.run && i.run.adapterOrigin !== 'fixture' ? i.run : undefined);
  const waitingText: Record<string, string> = {
    missing_capability: 'no registered worker offers this runtime and environment',
    local_only: 'this task must stay local and only cloud-inference workers match',
    cloud_not_authorized: 'cloud inference is not allowed by the project policy',
    budget_required: 'direct API billing needs spend authority and a profile budget',
    isolation_unverified: 'real adapters stay disabled until the isolation trial passes',
    wake_required: 'the only matching worker is an offline desktop; waking needs approval',
    worker_offline: 'every matching worker is offline',
    at_capacity: 'every matching worker is at capacity',
    policy_denied: 'the project policy denies running authorized work',
    approval_required: 'the project policy asks for approval before running',
    missing_skill: 'a selected skill has no published revision',
    stale_scope: 'the scope changed after this run was queued',
    dependencies_open: 'a prerequisite is not done',
    issue_not_ready: 'the issue is not in Todo',
    archived_project: 'the project is archived',
  };
  const reasonText = (r?: string | null) =>
    r ? (waitingText[r] ?? r) : 'an eligible worker can start it on its next claim';
  // Load the run behind a queued or blocked card once per issue version.
  $effect(() => {
    if (!ui.isHttp || !i || !['Todo', 'Blocked'].includes(i.state)) return;
    void i.version;
    const target = i;
    untrack(() => void ui.loadRun(target));
  });
  const incomplete = $derived(
    children.some((c) => c.state !== 'Done') || Boolean(blockingDecision) || Boolean(i?.blockedReason),
  );

  const h3 = 'text-[15px] font-semibold tracking-tight';
  let comment = $state('');
  // Planning states lead with the current requirements and scope, not an older revision's preview.
  // In review, Done, or a panel opened on a specific revision leads with the evidence.
  let tab = $state(
    untrack(() =>
      rev && (ui.revisionFocus || (i && ['In review', 'Done'].includes(i.state)))
        ? 'Preview'
        : 'Overview',
    ),
  );
  // Scope and prerequisite drafts belong to this open panel, so they survive tab switches.
  let planning = $state(planningDraft());
  let feedback = $state('');
  let mode = $state('');
  let wide = $state(false);
  let compare = $state(false);
  let recheck = $state(false);
  let path = $state('');
  let picking = $state(false);
  let anchor = $state('');
  let chosenProfileId = $state(
    untrack(
      () =>
        i?.assigneeId ||
        ui.data.agents.find((a) => a.name === (ui.pendingAssignee || i?.agent))?.id ||
        ui.data.agents[0]?.id ||
        '',
    ),
  );

  let apiFileText = $state('');
  let apiFileLoading = $state(false);
  let apiDiff = $state<DiffLine[]>([]);
  let apiDiffLoading = $state(false);

  const app = $derived(i?.type === 'App' || i?.artifactKind === 'html');
  const hasApiFiles = $derived(Boolean(rev?.files && rev.files.length > 0));
  const selectedProfile = $derived(
    ui.data.agents.find((a) => a.id === chosenProfileId || a.name === chosenProfileId) ??
      ui.data.agents[0],
  );
  const localFiles = $derived(app ? ['src/sidebar.css', 'review.md'] : ['review.md']);
  const activeApiFile = $derived(rev?.files?.find((f) => f.name === path) ?? rev?.files?.[0]);

  $effect(() => {
    if (!ui.isHttp || !activeApiFile || tab !== 'Files') return;
    const url = activeApiFile.url;
    let cancelled = false;
    apiFileLoading = true;
    ui.loadFileText(url)
      .then((text) => {
        if (!cancelled) apiFileText = text;
      })
      .catch(() => {
        if (!cancelled) apiFileText = 'Unable to load file content.';
      })
      .finally(() => {
        if (!cancelled) apiFileLoading = false;
      });
    return () => {
      cancelled = true;
    };
  });

  $effect(() => {
    if (!ui.isHttp || !app || tab !== 'Changes' || !i || !rev) return;
    const currentFile = rev.files?.[0];
    if (!currentFile) return;
    const prevRev = ui.selected > 0 ? i.revisions[ui.selected - 1] : undefined;
    const prevFile = prevRev?.files?.[0];
    let cancelled = false;
    apiDiffLoading = true;
    Promise.all([
      prevFile ? ui.loadFileText(prevFile.url) : Promise.resolve(''),
      ui.loadFileText(currentFile.url),
    ])
      .then(([beforeText, afterText]) => {
        if (!cancelled) apiDiff = diffLines(beforeText, afterText);
      })
      .catch(() => {
        if (!cancelled) apiDiff = [];
      })
      .finally(() => {
        if (!cancelled) apiDiffLoading = false;
      });
    return () => {
      cancelled = true;
    };
  });

  function annotate(element: string) {
    anchor = element;
    picking = false;
    mode = 'Changes requested';
  }

  const localContent = $derived(
    !i
      ? ''
      : (path || localFiles[0]) === 'src/sidebar.css'
        ? '.sidebar { width: ' + (ui.selected ? '12%' : '26%') + '; }'
        : '# ' +
          i.artifact +
          '\n\n' +
          (rev?.detail ?? '') +
          (i.key === 'DAY-8'
            ? '\n\nRice · Lidl · €1.89 / kg\nChicken breast · Aldi · €7.49 / kg\nPepsi Max · Rewe · €0.79 / L\n\nSample leaflets, 14–20 December. Fictional prices.'
            : ''),
  );

  function feedbackNotes(r: Revision | undefined): string[] {
    if (!r) return [];
    if (r.reviews && r.reviews.length > 0) {
      return r.reviews
        .filter((entry) => entry.feedback.trim().length > 0)
        .map((entry) => entry.feedback.trim());
    }
    return r.feedback ? [r.feedback] : [];
  }

  async function change(action: string) {
    if (!i || ui.busy) return;
    picking = false;
    const ok = await ui.verdict(i, ui.selected, action, (anchor ? '[' + anchor + '] ' : '') + feedback);
    if (ok) {
      anchor = '';
      mode = '';
      feedback = '';
      recheck = false;
    }
  }

  async function run() {
    if (!i || ui.busy) return;
    if (ui.isHttp) {
      if (!selectedProfile?.id) return;
      await ui.assign(i, selectedProfile.id, selectedProfile.name);
      return;
    }
    await ui.move(i, 'In progress');
  }

  function submit() {
    if (!i || ui.isHttp) return;
    ui.submit(
      i,
      i.revisions.length
        ? i.type === 'App'
          ? 'Compact navigation gives the chart more room.'
          : 'Revised sample · ' + i.revisions.at(-1)?.feedback
        : '',
    );
    tab = 'Preview';
    compare = false;
    recheck = false;
  }

  async function complete() {
    if (!i || ui.busy) return;
    const ok = ui.isHttp ? await ui.complete(i) : await ui.move(i, 'Done');
    if (ok) ui.drawer = '';
  }

  async function submitComment(e: SubmitEvent) {
    e.preventDefault();
    if (!i || !comment.trim() || ui.busy) return;
    const text = comment.trim();
    if (ui.isHttp) {
      if (!rev) return;
      const ok = await ui.verdict(i, ui.selected, 'Feedback', text);
      if (ok) comment = '';
      return;
    }
    i.comments.push({ from: 'You', to: i.agent || 'Project', text });
    i.events.unshift('You commented · ' + text);
    comment = '';
  }
</script>

{#snippet field(label: string, control: import('svelte').Snippet, extra = '')}
  <div class={cn('grid min-w-0 gap-2', extra)}>
    <Label class="grid gap-2 text-[13px] text-neutral-300">{label}{@render control()}</Label>
  </div>
{/snippet}

{#if !i}
  <p class="text-muted-foreground">Issue not found.</p>
{:else}
  <div class={cn('flex flex-col gap-4', wide && 'wide mx-auto max-w-[1130px]')}>
    {#if ui.conflict}
      <div
        class="flex items-center gap-2.5 rounded-xl border border-amber-800 bg-warning-subtle px-3.5 py-3 text-[13px] text-amber-100"
        role="alert"
      >
        <span>{ui.conflict}</span>
        <Button
          variant="ghost"
          size="icon-sm"
          class="ml-auto"
          aria-label="Dismiss conflict notice"
          onclick={() => ui.clearConflict()}
        >
          <X />
        </Button>
      </div>
    {/if}
    <div class="flex items-start gap-2.5">
      <h1 class="min-w-0 flex-1 text-[22px] leading-snug tracking-[-0.03em]">{i.title}</h1>
      <Button
        variant="ghost"
        size="icon"
        aria-label="Toggle full workspace"
        onclick={() => (wide = !wide)}
      >
        {#if wide}<Minimize2 />{:else}<Maximize2 />{/if}
      </Button>
    </div>
    <div class="flex flex-wrap items-center gap-2.5">
      <Badge variant="info">{i.state}</Badge><small class="text-xs text-muted-foreground">
        {ui.projectFor(i.key).name} · {i.agent || 'Unassigned'}
        {#if ui.isHttp}
          · v{i.version}{/if}
      </small>
      {#if rev}<NativeSelect
          class="ml-auto max-w-full"
          aria-label="Revision"
          bind:value={ui.selected}
          onchange={() => {
            recheck = false;
            mode = feedback = anchor = '';
            compare = picking = false;
            path = '';
          }}
        >
          {#each i.revisions as v, n}<NativeSelectOption value={n}>
              v{v.number ?? n + 1} · {v.verdict}
            </NativeSelectOption>{/each}
        </NativeSelect>{/if}
    </div>

    {#if archived}
      <Notice tone="neutral" role="note">
        This project is archived. You can still review and complete work; restore it to plan or start
        work.
      </Notice>
    {/if}

    {#if i.activeRun}
      <Card.Root class="gap-2 px-4 py-4" role="status" aria-live="polite">
        <div class="flex items-center gap-2.5">
          <strong class="font-medium">{i.run?.message || 'Fixture run in progress…'}</strong>
          <small class="ml-auto text-xs text-muted-foreground">{i.run?.progress ?? 0}%</small>
        </div>
        <Progress value={i.run?.progress ?? 0} max={100} class="h-1.5" />
        <small class="text-xs text-muted-foreground">
          Active runs lock board moves and survive browser refresh.
        </small>
      </Card.Root>
    {/if}

    <PageTabs
      class="my-0"
      items={[
        'Overview',
        ...(rev ? ['Preview', ...(app ? ['Changes'] : []), 'Files'] : []),
        'Discussion',
        'Execution',
      ]}
      active={tab}
      onselect={(t) => (tab = t)}
    />

    {#if tab === 'Overview'}
      <IssuePlanning {ui} {i} bind:draft={planning} />
      {#if i.blockedReason}<div>
          <h3 class={h3}>Blocker</h3>
          <p class="mt-2 text-muted-foreground">{i.blockedReason}</p>
        </div>{/if}
      <div class="flex flex-wrap gap-3">
        {#if ui.isHttp}
          {#snippet assignee()}<NativeSelect
              class="w-full"
              disabled={i.activeRun || ['In progress', 'Done'].includes(i.state) || ui.busy || archived}
              bind:value={chosenProfileId}
            >
              {#each ui.data.agents.filter((a) => !a.disabled && (!a.temporaryIssueId || a.temporaryIssueId === i.id)) as a}<NativeSelectOption
                  value={a.id ?? a.name}
                >
                  {a.name}{a.temporaryIssueId ? ' (temporary)' : ''}
                </NativeSelectOption>{/each}
            </NativeSelect>{/snippet}
          {#snippet priority()}<ServerSelect
              class="w-full"
              disabled={ui.busy || archived}
              value={i.priority}
              onchange={(e) => void ui.setPriority(i, e.currentTarget.value)}
            >
              {#each priorities as p}<option value={p}>{p}</option>{/each}
            </ServerSelect>{/snippet}
          {@render field('Assignee', assignee, 'flex-1')}
          {@render field('Priority', priority, 'flex-1')}
        {:else}
          {#snippet assignee()}<NativeSelect
              class="w-full"
              disabled={['In progress', 'In review', 'Done'].includes(i.state) || archived}
              bind:value={i.agent}
            >
              <NativeSelectOption value="">
                Unassigned
              </NativeSelectOption>{#each ui.data.agents as a}<NativeSelectOption>
                  {a.name}
                </NativeSelectOption>{/each}
            </NativeSelect>{/snippet}
          {#snippet priority()}<NativeSelect class="w-full" disabled={archived} bind:value={i.priority}>
              {#each priorities as p}<NativeSelectOption>{p}</NativeSelectOption>{/each}
            </NativeSelect>{/snippet}
          {@render field('Assignee', assignee, 'flex-1')}
          {@render field('Priority', priority, 'flex-1')}
        {/if}
      </div>
      {#if !i.parent}
        {@const project = ui.projectFor(i.key)}
        {#snippet epicPicker()}<ServerSelect
            class="w-full"
            disabled={ui.busy || Boolean(project.archivedAt) || i.activeRun}
            value={i.epicId ?? ''}
            onchange={(e) => {
              const next = e.currentTarget.value || null;
              // Show the stored membership until the server confirms the change.
              e.currentTarget.value = i.epicId ?? '';
              void ui.setIssueEpic(i, next);
            }}
          >
            <option value="">None</option>
            {#each project.epics as e (e.id)}<option value={e.id}>{e.title}</option>{/each}
          </ServerSelect>{/snippet}
        {@render field('Epic', epicPicker)}
        {#if children.length}<small class="text-xs text-muted-foreground">
            Subissues follow this issue’s epic.
          </small>{/if}
      {:else if i.epicId}
        <p class="text-muted-foreground">Epic · {i.epic} · inherited from {i.parent}</p>
      {/if}
      {#if !i.parent}<div class="flex items-center">
          <h3 class={h3}>Subissues</h3>
          <Button
            variant="link"
            class="ml-auto"
            disabled={i.state === 'Done' || ui.busy || archived}
            onclick={() => (ui.drawer = 'New subissue')}
          >
            <Plus />Add subissue
          </Button>
        </div>
        {#each children as c}<ListRow onclick={() => ui.review(c.key)}>
            <small>{c.key}</small>{c.title}<small class="ml-auto">{c.state}</small>
          </ListRow>{/each}
      {:else}<Button variant="link" class="self-start px-0" onclick={() => ui.review(i.parent)}>
          Open parent {i.parent}
        </Button>{/if}
      {#if decision}<Button class="self-start" onclick={() => ui.inbox(i.key)}>
          {decision.title}<ArrowRight />
        </Button>{/if}
    {:else if tab === 'Preview' && rev}
      <div class="flex flex-wrap items-center gap-2.5">
        <h3 class={h3}>{i.artifact}</h3>
        <small class="text-xs text-muted-foreground">
          v{rev.number ?? ui.selected + 1} · {rev.author}
        </small>
        {#if !ui.isHttp && app && latest && rev.verdict === 'Pending' && !compare && !mode}
          <Button variant="outline" aria-pressed={picking} onclick={() => (picking = !picking)}>
            <MousePointer2 />{picking ? 'Cancel selection' : 'Select element'}
          </Button>
        {/if}
        {#if ui.selected > 0}<Button
            variant="outline"
            class="ml-auto"
            onclick={() => {
              picking = false;
              compare = !compare;
            }}
          >
            <Columns2 />{compare ? 'Single view' : 'Compare'}
          </Button>{/if}
      </div>
      {#if compare && ui.selected > 0}
        <div class="grid grid-cols-1 gap-4 sm:grid-cols-2">
          {#each [ui.selected - 1, ui.selected] as index}
            {@const comparedRev = i.revisions[index]}
            <div class="flex min-w-0 flex-col gap-2.5">
              <div class="flex items-center">
                <strong class="font-semibold">v{comparedRev?.number ?? index + 1}</strong>
                <small class="ml-auto text-xs text-muted-foreground">{comparedRev?.verdict}</small>
              </div>
              <Evidence issue={i} {index} />
              <small class="text-xs text-muted-foreground">{comparedRev?.detail}</small>
              {#each feedbackNotes(comparedRev) as note}
                <Notice tone="neutral">Feedback on v{comparedRev?.number ?? index + 1} · {note}</Notice>
              {/each}
            </div>
          {/each}
        </div>
      {:else if !hasApiFiles && app && (!latest || rev.verdict !== 'Pending' || i.state !== 'In review') && !recheck}
        <Card.Root class="gap-2 px-5">
          <h3 class={h3}>Preview stopped</h3>
          <p class="text-muted-foreground">Version {ui.selected + 1} is retained for rechecks.</p>
          <Button variant="outline" class="self-start" onclick={() => (recheck = true)}>
            <Play />Restart preview
          </Button>
        </Card.Root>
      {:else}
        <Evidence issue={i} index={ui.selected} annotate={picking ? annotate : undefined} />
        {#if recheck}<Button variant="link" class="self-start px-0" onclick={() => (recheck = false)}>
            <Square />Stop recheck
          </Button>{/if}
      {/if}
      {#each feedbackNotes(rev) as note}
        <Notice tone="neutral">Feedback on v{rev.number ?? ui.selected + 1} · {note}</Notice>
      {/each}
      {#if rev.verdict === 'Accepted' && !latest}
        <Notice tone="neutral" role="note">
          Earlier revision, kept as history. Only the head revision’s review counts toward completing the
          issue.
        </Notice>
      {:else if rev.verdict === 'Accepted' && !['In review', 'Done'].includes(i.state)}
        <Notice tone="neutral" role="note">
          Accepted before the issue left review. Kept as history; it no longer completes the issue — a
          new run must be reviewed and accepted.
        </Notice>
      {/if}
    {:else if tab === 'Discussion'}
      {#if ui.isHttp && rev?.reviews?.length}
        {#each rev.reviews as r}
          <Card.Root class="gap-2 px-5 py-4">
            <div class="flex items-center gap-2">
              <b class="font-semibold">{r.author}</b><small
                class="ml-auto text-xs text-muted-foreground"
              >
                {r.verdict}
              </small>
            </div>
            <p class="text-muted-foreground">{r.feedback || 'Accepted revision.'}</p>
          </Card.Root>
        {/each}
      {:else}
        {#each i.comments as message}
          <Card.Root class="gap-2 px-5 py-4">
            <div class="flex items-center gap-2">
              <b class="font-semibold">{message.from}</b><ArrowRight
                class="text-muted-foreground"
              /><small class="text-xs text-muted-foreground">{message.to}</small>
            </div>
            <p class="text-muted-foreground">{message.text}</p>
          </Card.Root>
        {:else}<p class="text-muted-foreground">
            No comments yet. Messages here stay on this issue.
          </p>{/each}
      {/if}
      {#if !ui.isHttp || (rev && latest && i.state === 'In review')}
        <form class="flex flex-col gap-3" onsubmit={submitComment}>
          <Label class="grid gap-2 text-[13px] text-neutral-300">
            Comment<Textarea placeholder="Leave a note for the next iteration…" bind:value={comment} />
          </Label>
          <Button type="submit" variant="outline" class="ml-auto" disabled={!comment.trim() || ui.busy}>
            Add comment
          </Button>
        </form>
      {/if}
    {:else if tab === 'Changes'}
      {#if ui.isHttp && rev}
        <h3 class={h3}>
          {rev.files?.[0]?.name || 'index.html'} · {ui.selected
            ? `v${i.revisions[ui.selected - 1]?.number ?? ui.selected}`
            : 'Initial'} → v{rev.number ?? ui.selected + 1}
        </h3>
        {#if apiDiffLoading}
          <p class="text-muted-foreground">Loading diff…</p>
        {:else if apiDiff.length}
          <pre class="diff">{#each apiDiff as line}<span
                class={line.kind === 'add'
                  ? 'text-success'
                  : line.kind === 'remove'
                    ? 'text-red-300'
                    : ''}
                >{line.kind === 'add' ? '+ ' : line.kind === 'remove' ? '− ' : '  '}{line.text}</span
              >{'\n'}{/each}</pre>
        {:else}
          <p class="text-muted-foreground">{rev.detail}</p>
        {/if}
      {:else}
        <h3 class={h3}>
          src/sidebar.css · {ui.selected ? 'Previous revision' : 'Base'} → v{ui.selected + 1}
        </h3>
        <pre><span class="text-red-300">− width: {ui.selected ? '26' : '30'}%;</span>{'\n'}<span
            class="text-success">+ width: {ui.selected ? '12' : '26'}%;</span
          ></pre>
        <small class="text-xs text-muted-foreground">
          4 sample checks passed · Type checks, layout, keyboard access and navigation
        </small>
      {/if}
    {:else if tab === 'Files'}
      {#if hasApiFiles && rev?.files}
        <div class="flex flex-wrap gap-2">
          {#each rev.files as f}<Button
              variant={(activeApiFile?.name ?? '') === f.name ? 'secondary' : 'outline'}
              class={cn((activeApiFile?.name ?? '') === f.name && 'chosen ring-1 ring-primary/50')}
              onclick={() => (path = f.name)}
            >
              {f.name}
            </Button>{/each}
        </div>
        {#if activeApiFile}
          <small class="text-xs text-muted-foreground">
            {activeApiFile.mediaType} · sha256:{activeApiFile.digest.slice(0, 16)}
          </small>
          {#if apiFileLoading}
            <p class="text-muted-foreground">Loading file…</p>
          {:else}
            <pre>{apiFileText}</pre>
          {/if}
          <Button
            variant="outline"
            class="self-start"
            download={activeApiFile.name}
            href={activeApiFile.url}
          >
            <Download />Download file
          </Button>
        {/if}
      {:else}
        <div class="flex flex-wrap gap-2">
          {#each localFiles as f}<Button
              variant={(path || localFiles[0]) === f ? 'secondary' : 'outline'}
              class={cn((path || localFiles[0]) === f && 'chosen ring-1 ring-primary/50')}
              onclick={() => (path = f)}
            >
              {f}
            </Button>{/each}
        </div>
        <pre>{localContent}</pre>
        <Button
          variant="outline"
          class="self-start"
          download={(path || localFiles[0]).split('/').pop()}
          href={'data:text/plain;charset=utf-8,' + encodeURIComponent(localContent)}
        >
          <Download />Download file
        </Button>
      {/if}
    {:else}
      <div class="flex flex-col gap-2">
        {#if children.length}
          <h3 class={h3}>Assembly · {i.agent || 'Unassigned'}</h3>
          <p class="text-muted-foreground">
            {children.filter((c) => c.state === 'Done').length} of {children.length} contributions ready. The
            lead integrates and tests the combined result.
          </p>
          {#each children as child}
            <ListRow onclick={() => ui.review(child.key)}>
              <small>{child.key}</small>{child.agent || 'Unassigned'}<Badge
                variant="info"
                class="ml-auto"
              >
                {child.state === 'Done' ? 'Returned' : child.state}
              </Badge>
            </ListRow>
          {/each}
          <div class="h-3"></div>
        {/if}
        <h3 class={h3}>Run history</h3>
        <p class="text-muted-foreground">
          {ui.isHttp
            ? 'Recorded revision and review history · Local fixtures only'
            : 'Simulated events · Local fixtures only'}
        </p>
        {#each i.events as event}<ListRow>{event}</ListRow>{:else}<small
            class="text-xs text-muted-foreground"
          >
            No execution events.
          </small>{/each}
        {#if !ui.isHttp && rev}<details class="mt-4">
            <summary>Tool output · v{ui.selected + 1}</summary>
            <pre class="mt-3">{app
                ? '$ npm test\n4 sample checks passed'
                : '$ read fixture\n' + rev.detail}</pre>
          </details>{/if}
      </div>
    {/if}

    <div
      class="mt-2 flex flex-col gap-3 border-t pt-4.5 [&_small]:text-xs [&_small]:text-muted-foreground"
    >
      {#if waitingOn.length && ['Backlog', 'Todo', 'Blocked', 'In review'].includes(i.state)}
        <small role="note">
          Waiting on {waitingOn.map((p) => p.issue?.key ?? p.id).join(', ')}. The server refuses to
          authorize, start, request changes or complete until every prerequisite is Done.
        </small>
      {/if}
      {#if i.state === 'Backlog'}
        <div class="flex flex-wrap gap-2.5">
          <Button size="lg" disabled={ui.busy || archived} onclick={() => void ui.move(i, 'Todo')}>
            Authorize and queue
          </Button>
          {#if ui.isHttp && selectedProfile}
            <Button size="lg" variant="outline" disabled={ui.busy || archived} onclick={run}>
              <Play />Assign {selectedProfile.name} and start
            </Button>
          {/if}
        </div>
      {:else if i.state === 'Todo'}
        {#if !ui.isHttp && !i.agent}<p class="text-muted-foreground">
            Choose an assignee in Overview to begin.
          </p>{/if}
        {#if leased?.state === 'queued'}
          <small role="status" data-testid="run-waiting">
            Queued for a worker (attempt {leased.attempt ?? 1}). Waiting: {reasonText(
              leased.waitingReason,
            )}.
          </small>
          <Button
            size="lg"
            variant="outline"
            class="self-start"
            disabled={ui.busy}
            onclick={() => void ui.controlRun(i, 'stop')}
          >
            <Square />Withdraw queued run
          </Button>
        {:else if leased && ['failed', 'stopped', 'lost'].includes(leased.state)}
          <small role="status">Attempt {leased.attempt ?? 1} {leased.state}.</small>
          <Button
            size="lg"
            class="self-start"
            disabled={ui.busy || archived}
            onclick={() => void ui.controlRun(i, 'retry')}
          >
            <Play />Retry run (attempt {(leased.attempt ?? 1) + 1})
          </Button>
        {:else if ui.isHttp}
          <Button
            size="lg"
            class="self-start"
            disabled={!selectedProfile || ui.busy || archived}
            onclick={run}
          >
            <Play />Assign {selectedProfile?.name || 'specialist'} and start run
          </Button>
        {:else}
          <Button size="lg" class="self-start" disabled={!i.agent || ui.busy || archived} onclick={run}>
            <Play />Start {i.revisions.length ? 'next iteration' : 'simulated run'}
          </Button>
        {/if}
      {:else if i.state === 'In progress'}
        {#if leased}
          <small role="status" data-testid="run-status">
            {leased.message} · {leased.adapterOrigin === 'fake'
              ? 'deterministic fake adapter'
              : 'provider adapter'} · attempt {leased.attempt ?? 1}
          </small>
          <Button
            size="lg"
            variant="outline"
            class="self-start"
            disabled={ui.busy}
            onclick={() => void ui.controlRun(i, 'stop')}
          >
            <Square />Stop run
          </Button>
        {:else if ui.isHttp}
          <small>
            {i.run
              ? `${i.run.message} (${i.run.progress ?? 0}%) — waiting for fixture completion.`
              : 'Waiting for fixture run to finish…'}
          </small>
        {:else}
          <div class="flex flex-wrap gap-2.5">
            <Button
              size="lg"
              variant="outline"
              disabled={ui.busy || archived}
              onclick={() => {
                i.state = 'Todo';
                i.events.unshift('Stopped by owner');
              }}
            >
              Stop run
            </Button><Button size="lg" class="ml-auto" disabled={incomplete || ui.busy} onclick={submit}>
              Submit sample result
            </Button>
          </div>
          {#if incomplete}<small>
              Resolve outstanding decisions and subissues before submission.
            </small>{/if}
        {/if}
      {:else if i.state === 'In review' && rev && latest}
        {#if rev.verdict === 'Accepted'}
          <div class="flex flex-wrap items-center gap-2.5">
            <span class="flex items-center gap-1.5 text-success">
              <Check />Accepted v{rev.number ?? ui.selected + 1}
            </span><Button size="lg" class="ml-auto" disabled={incomplete || ui.busy} onclick={complete}>
              Complete issue
            </Button>
          </div>
          <small>
            {incomplete
              ? 'Resolve all decisions and subissues first.'
              : 'The issue is still open. Delivery requires separate authorization.'}
          </small>
        {:else if rev.verdict === 'Rejected'}
          {#if ui.isHttp}
            <Button
              size="lg"
              variant="outline"
              class="self-start"
              disabled={!selectedProfile || ui.busy || archived}
              onclick={run}
            >
              <Play />Start another attempt
            </Button>
          {:else}
            <Button
              size="lg"
              variant="outline"
              class="self-start"
              disabled={archived}
              onclick={() => (i.state = 'Todo')}
            >
              Queue another attempt
            </Button>
          {/if}
        {:else if mode}
          <Label class="grid gap-2 text-[13px] text-neutral-300">
            Feedback on v{rev.number ?? ui.selected + 1}{anchor ? ' · ' + anchor : ''}<Textarea
              aria-label="Revision feedback"
              placeholder="What should change?"
              disabled={ui.busy}
              bind:value={feedback}
            />
          </Label>
          <div class="flex items-center gap-2.5">
            <Button size="lg" variant="outline" disabled={ui.busy} onclick={() => (mode = anchor = '')}>
              Cancel
            </Button><Button
              size="lg"
              class="ml-auto"
              disabled={!feedback.trim() || ui.busy || (archived && mode === 'Changes requested')}
              onclick={() => void change(mode)}
            >
              {mode === 'Rejected' ? 'Reject revision' : 'Send feedback'}
            </Button>
          </div>
        {:else}
          <div class="flex flex-wrap gap-2.5">
            <Button
              size="lg"
              variant="destructive"
              disabled={ui.busy}
              onclick={() => {
                picking = false;
                mode = 'Rejected';
              }}
            >
              Reject
            </Button><Button
              size="lg"
              variant="outline"
              class="ml-auto"
              disabled={ui.busy || archived}
              title={archived ? 'Requesting changes starts work; restore the project first' : undefined}
              onclick={() => {
                picking = false;
                mode = 'Changes requested';
              }}
            >
              Request changes
            </Button><Button size="lg" disabled={ui.busy} onclick={() => void change('Accepted')}>
              <Check />Accept revision
            </Button>
          </div>
          <small>
            Acceptance applies only to v{rev.number ?? ui.selected + 1}. Nothing is merged or published.
          </small>
        {/if}
      {:else if rev && !latest}<Button
          size="lg"
          variant="outline"
          class="self-start"
          onclick={() => {
            ui.selected = i.revisions.length - 1;
            recheck = false;
          }}
        >
          View latest revision
        </Button>
      {:else if i.state === 'Blocked' && (ui.isHttp || !decision)}
        {#if leased?.state === 'lost' && leased.outputs?.length && !leased.reconciled}
          <small role="status">
            The worker's lease was lost after it uploaded {leased.outputs.length} output(s). Submit them for
            review once instead of redoing the work.
          </small>
          <Button
            size="lg"
            class="self-start"
            disabled={ui.busy || archived}
            onclick={() => void ui.controlRun(i, 'reconcile')}
          >
            Submit retained output
          </Button>
        {:else if leased && ['failed', 'stopped', 'lost'].includes(leased.state)}
          <Button
            size="lg"
            class="self-start"
            disabled={ui.busy || archived}
            onclick={() => void ui.controlRun(i, 'retry')}
          >
            <Play />Retry run (attempt {(leased.attempt ?? 1) + 1})
          </Button>
        {/if}
        {#if ui.isHttp}
          <Button
            size="lg"
            variant="outline"
            class="self-start"
            disabled={ui.busy || archived}
            onclick={() => void ui.move(i, 'Todo')}
          >
            Resolve blocker
          </Button>
        {:else}
          <Button
            size="lg"
            variant="outline"
            class="self-start"
            disabled={archived}
            onclick={() => {
              i.state = 'Backlog';
              i.events.unshift('Returned to planning');
            }}
          >
            Return to backlog
          </Button>
        {/if}
      {/if}
    </div>
  </div>
{/if}
