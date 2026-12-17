<script lang="ts">
  // PC-10 inbox additions: one open question per issue and key (K3) and agent edits to
  // review-required vault paths (K4). Answers and approvals are bound to the shown version.
  import HelpCircle from '@lucide/svelte/icons/circle-help';
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Label } from '#lib/components/ui/label/index.ts';
  import { Textarea } from '#lib/components/ui/textarea/index.ts';
  import { Badge } from '#lib/components/ui/badge/index.ts';
  import * as Card from '#lib/components/ui/card/index.ts';
  import { knowledge, type Clarification, type SkillDraft, type VaultProposal } from './knowledgeApi';

  let questions = $state<Clarification[]>([]);
  let proposals = $state<VaultProposal[]>([]);
  let skills = $state<SkillDraft[]>([]);
  let answers = $state<Record<string, string>>({});
  let texts = $state<Record<string, string>>({});
  let error = $state('');
  let busy = $state(false);

  async function load() {
    try {
      questions = (await knowledge.clarifications()).clarifications;
      proposals = (await knowledge.proposals()).proposals.filter((p) => p.state === 'pending');
      skills = (await knowledge.skillDrafts()).drafts.filter((d) => d.state === 'pending');
      texts = Object.fromEntries(skills.map((d) => [d.id, d.current.instructions]));
      error = '';
    } catch (e) {
      error = e instanceof Error ? e.message : 'Unable to load questions.';
    }
  }

  $effect(() => {
    void load();
  });

  async function act(fn: () => Promise<unknown>) {
    busy = true;
    try {
      await fn();
    } catch (e) {
      error = e instanceof Error ? e.message : 'Request failed.';
    } finally {
      busy = false;
      await load();
    }
  }
</script>

{#if error}<p role="alert" class="text-sm text-destructive">{error}</p>{/if}
{#each questions as q (q.id)}
  <Card.Root class="my-3 gap-3 px-5" aria-label={`Question on ${q.issueKey}`}>
    <div class="flex items-center gap-2">
      <HelpCircle class="size-4 text-muted-foreground" /><strong class="font-medium">
        Question · {q.issueKey}
      </strong><small class="ml-auto text-xs text-muted-foreground">from {q.askedByName}</small>
    </div>
    <p class="leading-relaxed">{q.question}</p>
    {#each q.checkedRefs as r}
      <div class="grid gap-1 text-xs">
        <span class="font-mono">
          {r.path}:{r.line}
          {#if r.stale}<Badge variant="outline">changed since checked</Badge>{/if}
        </span>
        <pre class="whitespace-pre-wrap text-muted-foreground">{r.excerpt}</pre>
      </div>
    {/each}
    <Label class="grid gap-2 text-[13px]">
      Answer<Textarea rows={3} bind:value={answers[q.id]} />
    </Label>
    <Button
      class="justify-self-start"
      disabled={busy || !answers[q.id]?.trim()}
      onclick={() => act(() => knowledge.answer(q, answers[q.id]))}
    >
      Send answer
    </Button>
  </Card.Root>
{/each}
{#each proposals as p (p.id)}
  <Card.Root class="my-3 gap-3 px-5" aria-label={`Vault edit ${p.path}`}>
    <strong class="font-medium">Vault edit · {p.path}</strong>
    <small class="text-xs text-muted-foreground">Proposed by {p.actorName}</small>
    <pre class="max-h-48 overflow-auto rounded-lg bg-muted p-3 text-xs">{p.content}</pre>
    <div class="flex gap-2">
      <Button variant="outline" disabled={busy} onclick={() => act(() => knowledge.decide(p, 'reject'))}>
        Reject
      </Button>
      <Button disabled={busy} onclick={() => act(() => knowledge.decide(p, 'approve'))}>
        Apply edit
      </Button>
    </div>
  </Card.Root>
{/each}
{#each skills as d (d.id)}
  {@const edited = texts[d.id] !== d.current.instructions}
  <Card.Root class="my-3 gap-3 px-5" aria-label={`Skill draft ${d.key}`}>
    <strong class="font-medium">Skill draft · {d.key}</strong>
    <small class="text-xs text-muted-foreground">
      When {d.current.trigger} · {d.projectKey ?? 'Global'} · by {d.proposedByName} ·
      {d.evidence.length} distinct owner corrections · v{d.current.number}
    </small>
    <Label class="grid gap-2 text-[13px]">
      Instructions<Textarea rows={5} bind:value={texts[d.id]} />
    </Label>
    <div class="flex flex-wrap gap-2">
      <Button
        variant="outline"
        disabled={busy || !edited}
        onclick={() => act(() => knowledge.reviseSkill(d, texts[d.id]))}
      >
        Save wording
      </Button>
      <Button
        variant="outline"
        disabled={busy}
        onclick={() => act(() => knowledge.reviewSkill(d, 'dismiss'))}
      >
        Dismiss
      </Button>
      <Button
        disabled={busy || edited}
        title={edited ? 'Save the wording first; approval applies to the saved text.' : ''}
        onclick={() => act(() => knowledge.reviewSkill(d, 'approve'))}
      >
        Approve v{d.current.number}
      </Button>
    </div>
  </Card.Root>
{/each}
