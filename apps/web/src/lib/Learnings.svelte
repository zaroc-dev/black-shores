<script lang="ts">
  // PC-10 agent panel → Learnings (L2). Corrections are already active; the owner inspects
  // wording, source, trigger, project and usage, and can edit, disable or retire them.
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Label } from '#lib/components/ui/label/index.ts';
  import { Textarea } from '#lib/components/ui/textarea/index.ts';
  import { Badge } from '#lib/components/ui/badge/index.ts';
  import * as Card from '#lib/components/ui/card/index.ts';
  import { knowledge, type Learning } from './knowledgeApi';

  let { actorId, name }: { actorId: string; name: string } = $props();
  let items = $state<Learning[]>([]);
  let drafts = $state<Record<string, string>>({});
  let error = $state('');
  let busy = $state(false);

  async function load() {
    try {
      items = (await knowledge.learnings(actorId)).learnings;
      drafts = Object.fromEntries(items.map((l) => [l.id, l.current.preferredAction]));
      error = '';
    } catch (e) {
      error = e instanceof Error ? e.message : 'Unable to load learnings.';
    }
  }

  $effect(() => {
    void actorId;
    void load();
  });

  async function change(l: Learning, c: Parameters<typeof knowledge.updateLearning>[1]) {
    busy = true;
    try {
      await knowledge.updateLearning(l, c);
    } catch (e) {
      error = e instanceof Error ? e.message : 'Update failed.';
    } finally {
      busy = false;
      await load();
    }
  }
</script>

{#if error}<p role="alert" class="text-sm text-destructive">{error}</p>{/if}
{#each items as l (l.id)}
  <Card.Root class="mt-3 max-w-190 gap-3 px-5" aria-label={`Learning ${l.current.trigger}`}>
    <div class="flex flex-wrap items-center gap-2">
      <strong class="font-medium">When {l.current.trigger}</strong>
      <Badge variant={l.state === 'active' ? 'success' : 'outline'}>{l.state}</Badge>
      <small class="ml-auto text-xs text-muted-foreground">
        v{l.current.number} · {l.projectKey ?? 'All projects'} · from {l.sourceIssueKey} · used in
        {l.usedBy} runs
      </small>
    </div>
    <small class="text-xs text-muted-foreground">
      Visible to you and {name} · Source {l.feedbackRef}
    </small>
    {#if l.current.avoid}<p class="text-sm">Avoid: {l.current.avoid}</p>{/if}
    <Label class="grid gap-2 text-[13px]">
      Instead<Textarea rows={2} disabled={l.state === 'retired'} bind:value={drafts[l.id]} />
    </Label>
    <div class="flex flex-wrap gap-2">
      <Button
        size="sm"
        disabled={busy || l.state === 'retired' || drafts[l.id] === l.current.preferredAction}
        onclick={() => change(l, { preferredAction: drafts[l.id] })}
      >
        Save wording
      </Button>
      {#if l.state !== 'retired'}
        <Button
          size="sm"
          variant="outline"
          disabled={busy}
          onclick={() => change(l, { state: l.state === 'active' ? 'disabled' : 'active' })}
        >
          {l.state === 'active' ? 'Disable' : 'Enable'}
        </Button>
        <Button
          size="sm"
          variant="ghost"
          disabled={busy}
          onclick={() => change(l, { state: 'retired' })}
        >
          Retire
        </Button>
      {/if}
    </div>
  </Card.Root>
{:else}<p class="my-2.5 text-muted-foreground">No learnings yet.</p>{/each}
