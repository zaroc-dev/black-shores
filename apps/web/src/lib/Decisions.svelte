<script lang="ts">
  import { ArrowLeft, ChevronRight, MessagesSquare, Check } from '@lucide/svelte';
  import type { Workspace } from './workspace.svelte';
  import Mark from './Mark.svelte';

  let { ui }: { ui: Workspace } = $props();
  let resolved = $state(false);
  const d = $derived(
    ui.data.pending.find((p) => (p.id ?? p.key) === ui.decision || p.key === ui.decision),
  );

  function inspect() {
    if (!d) return;
    const threadKey = d.threadId || d.key;
    const t = ui.data.threads.find((t) => t.id === threadKey) || ui.newThread(d.title, threadKey);
    if (!t.turns.length)
      t.turns.push({ text: 'What needs a decision on ' + d.context + '?', reply: d.message });
    ui.go('Conversation', t.id);
  }
</script>

{#if d}
  <div class="stack">
    <button class="link row" onclick={() => (ui.decision = '')}><ArrowLeft />All decisions</button>
    <Mark kind={d.key} />
    <h2>{d.title}</h2>
    <small>{d.context} · {d.key} · Iteration {d.iteration}</small>
    <p>{d.message}</p>
    <button class="secondary" onclick={inspect}><MessagesSquare />Open discussion</button>
    {#if d.key === 'skill' && !d.readOnly}<label>
        Proposed instructions<textarea disabled={!!d.resolved} bind:value={ui.data.skills[0].text}
        ></textarea>
      </label>
    {:else if ui.findOptional(d.key)}<button class="link" onclick={() => ui.review(d.key)}>
        Inspect {d.key}<ChevronRight />
      </button>{/if}
    <div class="panel">
      <h3>On approval</h3>
      <p>{d.outcome}</p>
      <small>
        {d.readOnly
          ? 'Read-only fixture context in slice 1. Review and act on the issue directly.'
          : 'Simulation only. No external actions.'}
      </small>
    </div>
    {#if d.resolved}<b>{d.resolved}</b>
    {:else if !d.readOnly}<div class="row">
        <button class="secondary grow" onclick={() => ui.resolve(d.key, false)}>Decline</button><button
          class="primary grow"
          disabled={d.key === 'skill' && !ui.data.skills[0]?.text.trim()}
          onclick={() => ui.resolve(d.key, true)}
        >
          Approve
        </button>
      </div>{/if}
  </div>
{:else}
  <div class="tabs">
    {#each [false, true] as r}<button class:active={r === resolved} onclick={() => (resolved = r)}>
        {r ? 'Resolved' : 'Pending · ' + ui.pending.length}
      </button>{/each}
  </div>
  {#each ui.data.pending.filter((p) => !!p.resolved === resolved) as item}
    <button class="line" onclick={() => (ui.decision = item.id ?? item.key)}>
      <Mark kind={item.key} /><span class="grow">
        <strong>{item.title}</strong><small>{item.context} · Iteration {item.iteration}</small>
      </span>{#if resolved}<small>{item.resolved}</small>{:else}<ChevronRight />{/if}
    </button>
  {:else}<div class="empty row">
      {#if ui.unloaded}
        {ui.loadError ? 'Unavailable until the local API responds.' : 'Loading…'}
      {:else}
        <Check />{resolved ? 'No resolved requests.' : 'You’re all caught up.'}
      {/if}
    </div>{/each}
{/if}
