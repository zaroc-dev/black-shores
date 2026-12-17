<script lang="ts">
  // Coordinator tool calls and approval prompts for one turn. Every string shown here is
  // provider output: rendered as plain text, never as markup or links.
  import ShieldAlert from '@lucide/svelte/icons/shield-alert';
  import Zap from '@lucide/svelte/icons/zap';
  import Wrench from '@lucide/svelte/icons/wrench';
  import Check from '@lucide/svelte/icons/check';
  import X from '@lucide/svelte/icons/x';
  import LoaderCircle from '@lucide/svelte/icons/loader-circle';
  import type { ApprovalChoice, ConversationApproval, Turn } from './fixtures';
  import type { Workspace } from './workspace.svelte';
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Badge } from '#lib/components/ui/badge/index.ts';

  let { ui, turn, name }: { ui: Workspace; turn: Turn; name: string } = $props();
  const tools = $derived(turn.tools ?? []);
  const approvals = $derived(turn.approvals ?? []);
  const running = $derived(tools.filter((t) => t.state === 'running').length);
  const failed = $derived(tools.filter((t) => t.state === 'error').length);

  const labels: Record<ApprovalChoice, string> = {
    once: 'Allow once',
    session: 'Allow for this session',
    deny: 'Deny',
  };

  function outcome(a: ConversationApproval) {
    const choice =
      a.choice === 'deny'
        ? 'Denied'
        : a.choice === 'session'
          ? 'Allowed for this session'
          : 'Allowed once';
    const who = a.decidedBy === 'auto' ? 'automatically (autonomous thread)' : 'by you';
    switch (a.state) {
      case 'answering':
        return `${choice} ${who} · sending to ${name}…`;
      case 'answered':
        return `${choice} ${who}`;
      case 'expired':
        return a.choice
          ? `${choice} ${who}, but ${name} had stopped waiting`
          : `Not answered in time · ${name} stopped waiting`;
      case 'failed':
        return `${choice} ${who}, but it could not be delivered${a.error ? ' · ' + a.error : ''}`;
      default:
        return '';
    }
  }

  function seconds(ms: number | null | undefined) {
    return ms == null ? '' : ms < 1000 ? `${ms} ms` : `${(ms / 1000).toFixed(1)} s`;
  }
</script>

{#if tools.length}
  <details class="group mt-2 mr-auto ml-11 w-[calc(100%-2.75rem)] text-sm" open={running > 0}>
    <summary
      class="flex w-fit cursor-pointer list-none items-center gap-1.5 rounded-md px-1.5 py-1 text-xs text-muted-foreground hover:bg-muted/50 hover:text-foreground"
    >
      <Wrench class="size-3.5" />
      {tools.length}
      {tools.length === 1 ? 'tool call' : 'tool calls'}{#if running}<span>
          · {running} running
        </span>{/if}{#if failed}<span class="text-destructive">· {failed} failed</span>{/if}
    </summary>
    <ol class="mt-1 flex flex-col gap-1.5 border-l border-border/70 pl-3" aria-label="Tool calls">
      {#each tools as call (call.id)}
        <li class="min-w-0">
          <div class="flex items-center gap-1.5 text-xs">
            {#if call.state === 'running'}<LoaderCircle
                class="size-3.5 animate-spin text-muted-foreground"
                aria-label="Running"
              />{:else if call.state === 'error'}<X
                class="size-3.5 text-destructive"
                aria-label="Failed"
              />{:else}<Check class="size-3.5 text-success" aria-label="Finished" />{/if}
            <code class="font-mono text-foreground">{call.tool}</code>
            {#if call.durationMs != null}<span class="text-muted-foreground">
                {seconds(call.durationMs)}
              </span>{/if}
          </div>
          {#if call.input}<code
              class="mt-0.5 line-clamp-3 block font-mono text-xs whitespace-pre-wrap text-muted-foreground [overflow-wrap:anywhere]"
            >
              {call.input}
            </code>{/if}
          {#if call.output}<pre
              class="mt-0.5 line-clamp-4 rounded bg-muted/40 px-2 py-1 font-mono text-xs whitespace-pre-wrap text-muted-foreground [overflow-wrap:anywhere]">{call.output}</pre>{/if}
        </li>
      {/each}
    </ol>
  </details>
{/if}

{#each approvals as approval (approval.id)}
  <div
    class="mt-2 ml-11 rounded-xl border px-3.5 py-3 text-sm {approval.state === 'pending'
      ? 'border-warning/50 bg-warning-subtle/40'
      : 'border-border bg-card/40'}"
    role="group"
    aria-label="Approval request"
  >
    <div class="flex flex-wrap items-center gap-2 text-xs font-medium">
      {#if approval.decidedBy === 'auto'}<Zap class="size-3.5 text-warning" />{:else}<ShieldAlert
          class="size-3.5 text-warning"
        />{/if}
      {name} asks to run
      {#if approval.description}<Badge variant="warning">{approval.description}</Badge>{/if}
    </div>
    <pre
      class="mt-2 max-h-40 overflow-auto rounded-md bg-neutral-950/60 px-2.5 py-2 font-mono text-xs whitespace-pre-wrap text-foreground [overflow-wrap:anywhere]">{approval.command ||
        '(no command shown)'}</pre>
    {#if approval.state === 'pending'}
      <div class="mt-2.5 flex flex-wrap gap-1.5">
        {#each approval.choices as choice}
          <Button
            size="sm"
            variant={choice === 'deny' ? 'destructive' : choice === 'once' ? 'default' : 'outline'}
            onclick={() => ui.decideApproval(approval, choice)}
          >
            {labels[choice]}
          </Button>
        {/each}
      </div>
    {:else}
      <p
        class="mt-2 text-xs {approval.state === 'expired' || approval.state === 'failed'
          ? 'text-destructive'
          : 'text-muted-foreground'}"
        role="status"
      >
        {outcome(approval)}
      </p>
    {/if}
  </div>
{/each}
