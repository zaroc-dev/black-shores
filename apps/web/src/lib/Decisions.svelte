<script lang="ts">
  import ArrowLeft from '@lucide/svelte/icons/arrow-left';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import MessagesSquare from '@lucide/svelte/icons/messages-square';
  import Check from '@lucide/svelte/icons/check';
  import type { Workspace } from './workspace.svelte';
  import Mark from './Mark.svelte';
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Label } from '#lib/components/ui/label/index.ts';
  import { Textarea } from '#lib/components/ui/textarea/index.ts';
  import * as Card from '#lib/components/ui/card/index.ts';
  import ListRow from '#lib/components/ListRow.svelte';
  import PageTabs from '#lib/components/PageTabs.svelte';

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
  <div class="flex flex-col items-start gap-4">
    <Button variant="link" class="px-0" onclick={() => (ui.decision = '')}>
      <ArrowLeft />All decisions
    </Button>
    <Mark kind={d.key} />
    <h2 class="text-[19px]">{d.title}</h2>
    <small class="-mt-2 text-xs text-muted-foreground">
      {d.context} · {d.key} · Iteration {d.iteration}
    </small>
    <p class="leading-relaxed text-muted-foreground">{d.message}</p>
    <Button variant="outline" onclick={inspect}><MessagesSquare />Open discussion</Button>
    {#if d.key === 'skill' && !d.readOnly}<Label class="grid w-full gap-2 text-[13px] text-neutral-300">
        Proposed instructions<Textarea disabled={!!d.resolved} bind:value={ui.data.skills[0].text} />
      </Label>
    {:else if ui.findOptional(d.key)}<Button
        variant="link"
        class="px-0"
        onclick={() => ui.review(d.key)}
      >
        Inspect {d.key}<ChevronRight />
      </Button>{/if}
    <Card.Root class="w-full gap-2 px-5">
      <h3 class="text-[15px]">On approval</h3>
      <p class="text-muted-foreground">{d.outcome}</p>
      <small class="text-xs text-muted-foreground">
        {d.readOnly
          ? 'Read-only fixture context in slice 1. Review and act on the issue directly.'
          : 'Simulation only. No external actions.'}
      </small>
    </Card.Root>
    {#if d.resolved}<b class="font-semibold">{d.resolved}</b>
    {:else if !d.readOnly}<div class="flex w-full gap-2.5">
        <Button size="lg" variant="outline" class="flex-1" onclick={() => ui.resolve(d.key, false)}>
          Decline
        </Button><Button
          size="lg"
          class="flex-1"
          disabled={d.key === 'skill' && !ui.data.skills[0]?.text.trim()}
          onclick={() => ui.resolve(d.key, true)}
        >
          Approve
        </Button>
      </div>{/if}
  </div>
{:else}
  <PageTabs
    class="mt-0"
    items={[false, true]}
    active={resolved}
    label={(r) => (r ? 'Resolved' : 'Pending · ' + ui.pending.length)}
    onselect={(r) => (resolved = r)}
  />
  {#each ui.data.pending.filter((p) => !!p.resolved === resolved) as item}
    <ListRow onclick={() => (ui.decision = item.id ?? item.key)}>
      <Mark kind={item.key} /><span class="grid min-w-0 flex-1 gap-0.5">
        <strong class="font-medium">{item.title}</strong><small>
          {item.context} · Iteration {item.iteration}
        </small>
      </span>{#if resolved}<small>{item.resolved}</small>{:else}<ChevronRight
          class="text-muted-foreground"
        />{/if}
    </ListRow>
  {:else}<div class="flex items-center gap-2.5 px-1 py-7 text-muted-foreground">
      {#if ui.unloaded}
        {ui.loadError ? 'Unavailable until the local API responds.' : 'Loading…'}
      {:else}
        <Check class="text-success" />{resolved ? 'No resolved requests.' : 'You’re all caught up.'}
      {/if}
    </div>{/each}
{/if}
