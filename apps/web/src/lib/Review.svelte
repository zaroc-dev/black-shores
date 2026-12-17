<script lang="ts">
  import {
    Maximize2,
    Minimize2,
    Plus,
    Check,
    ArrowRight,
    Download,
    Play,
    Square,
    Columns2,
    MousePointer2,
    X,
  } from '@lucide/svelte';
  import { priorities, type Revision } from './fixtures';
  import { diffLines, type DiffLine } from './markdown';
  import type { Workspace } from './workspace.svelte';
  import Evidence from './Evidence.svelte';
  import IssuePlanning, { planningDraft } from './IssuePlanning.svelte';
  import { untrack } from 'svelte';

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
  const incomplete = $derived(
    children.some((c) => c.state !== 'Done') || Boolean(blockingDecision) || Boolean(i?.blockedReason),
  );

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

{#if !i}
  <p>Issue not found.</p>
{:else}
  <div class:wide class="stack">
    {#if ui.conflict}
      <div class="conflict-banner" role="alert">
        <span>{ui.conflict}</span>
        <button
          class="icon push"
          aria-label="Dismiss conflict notice"
          onclick={() => ui.clearConflict()}
        >
          <X />
        </button>
      </div>
    {/if}
    <div class="row">
      <h1 class="grow">{i.title}</h1>
      <button class="icon" aria-label="Toggle full workspace" onclick={() => (wide = !wide)}>
        {#if wide}<Minimize2 />{:else}<Maximize2 />{/if}
      </button>
    </div>
    <div class="row wrap">
      <span class="chip blue">{i.state}</span><small>
        {ui.projectFor(i.key).name} · {i.agent || 'Unassigned'}
        {#if ui.isHttp}
          · v{i.version}{/if}
      </small>
      {#if rev}<select
          class="push"
          aria-label="Revision"
          bind:value={ui.selected}
          onchange={() => {
            recheck = false;
            mode = feedback = anchor = '';
            compare = picking = false;
            path = '';
          }}
        >
          {#each i.revisions as v, n}<option value={n}>v{v.number ?? n + 1} · {v.verdict}</option>{/each}
        </select>{/if}
    </div>

    {#if archived}
      <p class="panel" role="note">
        This project is archived. You can still review and complete work; restore it to plan or start
        work.
      </p>
    {/if}

    {#if i.activeRun}
      <div class="panel stack run-panel" role="status" aria-live="polite">
        <div class="row">
          <strong>{i.run?.message || 'Fixture run in progress…'}</strong>
          <small class="push">{i.run?.progress ?? 0}%</small>
        </div>
        <progress value={i.run?.progress ?? 0} max="100"></progress>
        <small>Active runs lock board moves and survive browser refresh.</small>
      </div>
    {/if}

    <div class="tabs">
      {#each ['Overview', ...(rev ? ['Preview', ...(app ? ['Changes'] : []), 'Files'] : []), 'Discussion', 'Execution'] as t}<button
          class:active={tab === t}
          onclick={() => (tab = t)}
        >
          {t}
        </button>{/each}
    </div>

    {#if tab === 'Overview'}
      <IssuePlanning {ui} {i} bind:draft={planning} />
      {#if i.blockedReason}<div>
          <h3>Blocker</h3>
          <p>{i.blockedReason}</p>
        </div>{/if}
      <div class="row">
        {#if ui.isHttp}
          <label class="grow">
            Assignee<select
              disabled={i.activeRun || ['In progress', 'Done'].includes(i.state) || ui.busy || archived}
              bind:value={chosenProfileId}
            >
              {#each ui.data.agents as a}<option value={a.id ?? a.name}>{a.name}</option>{/each}
            </select>
          </label>
          <label class="grow">
            Priority<select
              disabled={ui.busy || archived}
              value={i.priority}
              onchange={(e) => void ui.setPriority(i, e.currentTarget.value)}
            >
              {#each priorities as p}<option value={p}>{p}</option>{/each}
            </select>
          </label>
        {:else}
          <label class="grow">
            Assignee<select
              disabled={['In progress', 'In review', 'Done'].includes(i.state) || archived}
              bind:value={i.agent}
            >
              <option value="">Unassigned</option>{#each ui.data.agents as a}<option>
                  {a.name}
                </option>{/each}
            </select>
          </label>
          <label class="grow">
            Priority<select disabled={archived} bind:value={i.priority}>
              {#each priorities as p}<option>{p}</option>{/each}
            </select>
          </label>
        {/if}
      </div>
      {#if !i.parent}
        {@const project = ui.projectFor(i.key)}
        <label>
          Epic<select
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
          </select>
        </label>
        {#if children.length}<small>Subissues follow this issue’s epic.</small>{/if}
      {:else if i.epicId}
        <p class="inherited">Epic · {i.epic} · inherited from {i.parent}</p>
      {/if}
      {#if !i.parent}<div class="row">
          <h3>Subissues</h3>
          <button
            class="link push"
            disabled={i.state === 'Done' || ui.busy || archived}
            onclick={() => (ui.drawer = 'New subissue')}
          >
            <Plus />Add subissue
          </button>
        </div>
        {#each children as c}<button class="line" onclick={() => ui.review(c.key)}>
            <small>{c.key}</small>{c.title}<small class="push">{c.state}</small>
          </button>{/each}
      {:else}<button class="link" onclick={() => ui.review(i.parent)}>
          Open parent {i.parent}
        </button>{/if}
      {#if decision}<button class="primary" onclick={() => ui.inbox(i.key)}>
          {decision.title}<ArrowRight />
        </button>{/if}
    {:else if tab === 'Preview' && rev}
      <div class="row wrap">
        <h3>{i.artifact}</h3>
        <small>v{rev.number ?? ui.selected + 1} · {rev.author}</small>
        {#if !ui.isHttp && app && latest && rev.verdict === 'Pending' && !compare && !mode}
          <button class="secondary" aria-pressed={picking} onclick={() => (picking = !picking)}>
            <MousePointer2 />{picking ? 'Cancel selection' : 'Select element'}
          </button>
        {/if}
        {#if ui.selected > 0}<button
            class="secondary push"
            onclick={() => {
              picking = false;
              compare = !compare;
            }}
          >
            <Columns2 />{compare ? 'Single view' : 'Compare'}
          </button>{/if}
      </div>
      {#if compare && ui.selected > 0}
        <div class="comparison">
          {#each [ui.selected - 1, ui.selected] as index}
            {@const comparedRev = i.revisions[index]}
            <div class="stack compare-col">
              <div class="row">
                <strong>v{comparedRev?.number ?? index + 1}</strong>
                <small class="push">{comparedRev?.verdict}</small>
              </div>
              <Evidence issue={i} {index} />
              <small>{comparedRev?.detail}</small>
              {#each feedbackNotes(comparedRev) as note}
                <p class="feedback-note">Feedback on v{comparedRev?.number ?? index + 1} · {note}</p>
              {/each}
            </div>
          {/each}
        </div>
      {:else if !hasApiFiles && app && (!latest || rev.verdict !== 'Pending' || i.state !== 'In review') && !recheck}
        <div class="panel">
          <h3>Preview stopped</h3>
          <p>Version {ui.selected + 1} is retained for rechecks.</p>
          <button class="secondary" onclick={() => (recheck = true)}><Play />Restart preview</button>
        </div>
      {:else}
        <Evidence issue={i} index={ui.selected} annotate={picking ? annotate : undefined} />
        {#if recheck}<button class="link" onclick={() => (recheck = false)}>
            <Square />Stop recheck
          </button>{/if}
      {/if}
      {#each feedbackNotes(rev) as note}
        <p class="feedback-note">Feedback on v{rev.number ?? ui.selected + 1} · {note}</p>
      {/each}
      {#if rev.verdict === 'Accepted' && !latest}
        <p class="feedback-note" role="note">
          Earlier revision, kept as history. Only the head revision’s review counts toward completing the
          issue.
        </p>
      {:else if rev.verdict === 'Accepted' && !['In review', 'Done'].includes(i.state)}
        <p class="feedback-note" role="note">
          Accepted before the issue left review. Kept as history; it no longer completes the issue — a
          new run must be reviewed and accepted.
        </p>
      {/if}
    {:else if tab === 'Discussion'}
      {#if ui.isHttp && rev?.reviews?.length}
        {#each rev.reviews as r}
          <div class="panel">
            <div class="row"><b>{r.author}</b><small class="push">{r.verdict}</small></div>
            <p>{r.feedback || 'Accepted revision.'}</p>
          </div>
        {/each}
      {:else}
        {#each i.comments as message}
          <div class="panel">
            <div class="row"><b>{message.from}</b><ArrowRight /><small>{message.to}</small></div>
            <p>{message.text}</p>
          </div>
        {:else}<p>No comments yet. Messages here stay on this issue.</p>{/each}
      {/if}
      {#if !ui.isHttp || (rev && latest && i.state === 'In review')}
        <form class="stack" onsubmit={submitComment}>
          <label>
            Comment<textarea placeholder="Leave a note for the next iteration…" bind:value={comment}
            ></textarea>
          </label>
          <button class="secondary push" disabled={!comment.trim() || ui.busy}>Add comment</button>
        </form>
      {/if}
    {:else if tab === 'Changes'}
      {#if ui.isHttp && rev}
        <h3>
          {rev.files?.[0]?.name || 'index.html'} · {ui.selected
            ? `v${i.revisions[ui.selected - 1]?.number ?? ui.selected}`
            : 'Initial'} → v{rev.number ?? ui.selected + 1}
        </h3>
        {#if apiDiffLoading}
          <p>Loading diff…</p>
        {:else if apiDiff.length}
          <pre class="diff">{#each apiDiff as line}<span class={line.kind}
                >{line.kind === 'add' ? '+ ' : line.kind === 'remove' ? '− ' : '  '}{line.text}</span
              >{'\n'}{/each}</pre>
        {:else}
          <p>{rev.detail}</p>
        {/if}
      {:else}
        <h3>src/sidebar.css · {ui.selected ? 'Previous revision' : 'Base'} → v{ui.selected + 1}</h3>
        <pre><span style="color:#ffadb9">− width: {ui.selected ? '26' : '30'}%;</span>{'\n'}<span
            style="color:var(--green)">+ width: {ui.selected ? '12' : '26'}%;</span
          ></pre>
        <small>4 sample checks passed · Type checks, layout, keyboard access and navigation</small>
      {/if}
    {:else if tab === 'Files'}
      {#if hasApiFiles && rev?.files}
        <div class="row wrap">
          {#each rev.files as f}<button
              class="secondary"
              class:chosen={(activeApiFile?.name ?? '') === f.name}
              onclick={() => (path = f.name)}
            >
              {f.name}
            </button>{/each}
        </div>
        {#if activeApiFile}
          <small>{activeApiFile.mediaType} · sha256:{activeApiFile.digest.slice(0, 16)}</small>
          {#if apiFileLoading}
            <p>Loading file…</p>
          {:else}
            <pre>{apiFileText}</pre>
          {/if}
          <a class="secondary" download={activeApiFile.name} href={activeApiFile.url}>
            <Download />Download file
          </a>
        {/if}
      {:else}
        <div class="row wrap">
          {#each localFiles as f}<button
              class="secondary"
              class:chosen={(path || localFiles[0]) === f}
              onclick={() => (path = f)}
            >
              {f}
            </button>{/each}
        </div>
        <pre>{localContent}</pre>
        <a
          class="secondary"
          download={(path || localFiles[0]).split('/').pop()}
          href={'data:text/plain;charset=utf-8,' + encodeURIComponent(localContent)}
        >
          <Download />Download file
        </a>
      {/if}
    {:else}
      <div>
        {#if children.length}
          <h3>Assembly · {i.agent || 'Unassigned'}</h3>
          <p>
            {children.filter((c) => c.state === 'Done').length} of {children.length} contributions ready. The
            lead integrates and tests the combined result.
          </p>
          {#each children as child}
            <button class="line" onclick={() => ui.review(child.key)}>
              <small>{child.key}</small>{child.agent || 'Unassigned'}<span class="push chip blue">
                {child.state === 'Done' ? 'Returned' : child.state}
              </span>
            </button>
          {/each}
          <br />
        {/if}
        <h3>Run history</h3>
        <p>
          {ui.isHttp
            ? 'Recorded revision and review history · Local fixtures only'
            : 'Simulated events · Local fixtures only'}
        </p>
        {#each i.events as event}<div class="line">{event}</div>{:else}<small>
            No execution events.
          </small>{/each}
        {#if !ui.isHttp && rev}<details>
            <summary>Tool output · v{ui.selected + 1}</summary>
            <pre>{app ? '$ npm test\n4 sample checks passed' : '$ read fixture\n' + rev.detail}</pre>
          </details>{/if}
      </div>
    {/if}

    <div class="actions stack">
      {#if waitingOn.length && ['Backlog', 'Todo', 'Blocked', 'In review'].includes(i.state)}
        <small role="note">
          Waiting on {waitingOn.map((p) => p.issue?.key ?? p.id).join(', ')}. The server refuses to
          authorize, start, request changes or complete until every prerequisite is Done.
        </small>
      {/if}
      {#if i.state === 'Backlog'}
        <div class="row wrap">
          <button class="primary" disabled={ui.busy || archived} onclick={() => void ui.move(i, 'Todo')}>
            Authorize and queue
          </button>
          {#if ui.isHttp && selectedProfile}
            <button class="secondary" disabled={ui.busy || archived} onclick={run}>
              <Play />Assign {selectedProfile.name} and start
            </button>
          {/if}
        </div>
      {:else if i.state === 'Todo'}
        {#if !ui.isHttp && !i.agent}<p>Choose an assignee in Overview to begin.</p>{/if}
        {#if ui.isHttp}
          <button class="primary" disabled={!selectedProfile || ui.busy || archived} onclick={run}>
            <Play />Assign {selectedProfile?.name || 'specialist'} and start run
          </button>
        {:else}
          <button class="primary" disabled={!i.agent || ui.busy || archived} onclick={run}>
            <Play />Start {i.revisions.length ? 'next iteration' : 'simulated run'}
          </button>
        {/if}
      {:else if i.state === 'In progress'}
        {#if ui.isHttp}
          <small>
            {i.run
              ? `${i.run.message} (${i.run.progress}%) — waiting for fixture completion.`
              : 'Waiting for fixture run to finish…'}
          </small>
        {:else}
          <div class="row wrap">
            <button
              class="secondary"
              disabled={ui.busy || archived}
              onclick={() => {
                i.state = 'Todo';
                i.events.unshift('Stopped by owner');
              }}
            >
              Stop run
            </button><button class="primary push" disabled={incomplete || ui.busy} onclick={submit}>
              Submit sample result
            </button>
          </div>
          {#if incomplete}<small>
              Resolve outstanding decisions and subissues before submission.
            </small>{/if}
        {/if}
      {:else if i.state === 'In review' && rev && latest}
        {#if rev.verdict === 'Accepted'}
          <div class="row wrap">
            <span class="row" style="color:var(--green)">
              <Check />Accepted v{rev.number ?? ui.selected + 1}
            </span><button class="primary push" disabled={incomplete || ui.busy} onclick={complete}>
              Complete issue
            </button>
          </div>
          <small>
            {incomplete
              ? 'Resolve all decisions and subissues first.'
              : 'The issue is still open. Delivery requires separate authorization.'}
          </small>
        {:else if rev.verdict === 'Rejected'}
          {#if ui.isHttp}
            <button class="secondary" disabled={!selectedProfile || ui.busy || archived} onclick={run}>
              <Play />Start another attempt
            </button>
          {:else}
            <button class="secondary" disabled={archived} onclick={() => (i.state = 'Todo')}>
              Queue another attempt
            </button>
          {/if}
        {:else if mode}
          <label>
            Feedback on v{rev.number ?? ui.selected + 1}{anchor ? ' · ' + anchor : ''}<textarea
              aria-label="Revision feedback"
              placeholder="What should change?"
              disabled={ui.busy}
              bind:value={feedback}></textarea>
          </label>
          <div class="row">
            <button class="secondary" disabled={ui.busy} onclick={() => (mode = anchor = '')}>
              Cancel
            </button><button
              class="primary push"
              disabled={!feedback.trim() || ui.busy || (archived && mode === 'Changes requested')}
              onclick={() => void change(mode)}
            >
              {mode === 'Rejected' ? 'Reject revision' : 'Send feedback'}
            </button>
          </div>
        {:else}
          <div class="row wrap">
            <button
              class="danger"
              disabled={ui.busy}
              onclick={() => {
                picking = false;
                mode = 'Rejected';
              }}
            >
              Reject
            </button><button
              class="secondary push"
              disabled={ui.busy || archived}
              title={archived ? 'Requesting changes starts work; restore the project first' : undefined}
              onclick={() => {
                picking = false;
                mode = 'Changes requested';
              }}
            >
              Request changes
            </button><button class="primary" disabled={ui.busy} onclick={() => void change('Accepted')}>
              <Check />Accept revision
            </button>
          </div>
          <small>
            Acceptance applies only to v{rev.number ?? ui.selected + 1}. Nothing is merged or published.
          </small>
        {/if}
      {:else if rev && !latest}<button
          class="secondary"
          onclick={() => {
            ui.selected = i.revisions.length - 1;
            recheck = false;
          }}
        >
          View latest revision
        </button>
      {:else if i.state === 'Blocked' && (ui.isHttp || !decision)}
        {#if ui.isHttp}
          <button
            class="secondary"
            disabled={ui.busy || archived}
            onclick={() => void ui.move(i, 'Todo')}
          >
            Resolve blocker
          </button>
        {:else}
          <button
            class="secondary"
            disabled={archived}
            onclick={() => {
              i.state = 'Backlog';
              i.events.unshift('Returned to planning');
            }}
          >
            Return to backlog
          </button>
        {/if}
      {/if}
    </div>
  </div>
{/if}

<style>
  .tabs {
    margin: 0;
  }
  .wide {
    max-width: 1130px;
    margin: auto;
  }
  .row select.push {
    width: auto;
    max-width: 100%;
  }
  .comparison {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 15px;
  }
  .compare-col {
    gap: 10px;
    min-width: 0;
  }
  .feedback-note {
    margin: 4px 0;
    padding: 10px 12px;
    border-radius: 10px;
    background: #141e2b;
    border: 1px solid var(--line);
    color: var(--text);
  }
  .conflict-banner {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 14px;
    border-radius: 12px;
    border: 1px solid #6b4e2b;
    background: #281f16;
    color: #ffe3ba;
    font-size: 13px;
  }
  .run-panel {
    gap: 8px;
  }
  .run-panel progress {
    width: 100%;
    height: 7px;
    accent-color: var(--blue);
  }
  .diff .add {
    color: var(--green);
  }
  .diff .remove {
    color: #ffadb9;
  }
  .actions {
    border-top: 1px solid var(--line);
    padding-top: 18px;
    margin-top: 8px;
  }
  summary {
    cursor: pointer;
    color: var(--blue);
    margin-top: 20px;
  }
  @media (max-width: 540px) {
    .comparison {
      grid-template-columns: 1fr;
    }
  }
</style>
