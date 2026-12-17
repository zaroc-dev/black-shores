<script lang="ts">
  import ArrowLeft from '@lucide/svelte/icons/arrow-left';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import MessagesSquare from '@lucide/svelte/icons/messages-square';
  import Check from '@lucide/svelte/icons/check';
  import type { Workspace } from './workspace.svelte';
  import Mark from './Mark.svelte';
  import Clarifications from './Clarifications.svelte';
  import { Badge } from '#lib/components/ui/badge/index.ts';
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
      {#if d.policyVersion}· Policy v{d.policyVersion}{/if}
    </small>
    {#if d.action || d.targetDigest || d.requestedBy}
      <div class="flex flex-wrap gap-1.5">
        {#if d.action}<Badge variant="outline">{d.action}</Badge>{/if}
        {#if d.targetDigest}<Badge variant="secondary" class="font-mono text-xs">
            {d.targetDigest}
          </Badge>{/if}
        {#if d.requestedBy}<Badge variant="outline">by {d.requestedBy}</Badge>{/if}
        {#if d.resolvedSurface}<Badge variant="outline">via {d.resolvedSurface}</Badge>{/if}
      </div>
    {/if}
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
          : ui.isHttp
            ? 'Pinned to this exact target digest and issue scope. Resolves once across all surfaces.'
            : 'Simulation only. No external actions.'}
      </small>
    </Card.Root>
    {#if d.resolved}
      <div class="flex w-full items-center justify-between gap-2">
        <b class="font-semibold">
          {d.resolved}{d.resolvedSurface ? ` via ${d.resolvedSurface}` : ''}
        </b>
        {#if ui.isHttp && !d.readOnly && d.status === 'approved'}
          <Button
            size="sm"
            variant="destructive"
            disabled={ui.busy}
            onclick={() => void ui.revokeDecision(d, 'Revoked from web inbox')}
          >
            Revoke approval
          </Button>
        {/if}
      </div>
    {:else if !d.readOnly}<div class="flex w-full gap-2.5">
        <Button
          size="lg"
          variant="outline"
          class="flex-1"
          disabled={ui.busy}
          onclick={() => ui.resolve(d.id ?? d.key, false)}
        >
          Decline
        </Button><Button
          size="lg"
          class="flex-1"
          disabled={ui.busy || (d.key === 'skill' && !ui.data.skills[0]?.text.trim())}
          onclick={() => ui.resolve(d.id ?? d.key, true)}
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
  {#if ui.isHttp && !resolved}<Clarifications />{/if}
  {#each ui.data.pending.filter((p) => !!p.resolved === resolved) as item (item.id ?? item.key)}
    <ListRow onclick={() => (ui.decision = item.id ?? item.key)}>
      <Mark kind={item.key} /><span class="grid min-w-0 flex-1 gap-0.5">
        <strong class="font-medium">{item.title}</strong><small>
          {item.context} · Iteration {item.iteration}
          {#if item.action}· {item.action}{/if}
          {#if item.resolvedSurface}· via {item.resolvedSurface}{/if}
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
