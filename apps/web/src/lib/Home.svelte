<script lang="ts">
  import { onMount, tick } from 'svelte';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import ChevronDown from '@lucide/svelte/icons/chevron-down';
  import ArrowUp from '@lucide/svelte/icons/arrow-up';
  import Paperclip from '@lucide/svelte/icons/paperclip';
  import Layers from '@lucide/svelte/icons/layers';
  import History from '@lucide/svelte/icons/history';
  import CornerDownRight from '@lucide/svelte/icons/corner-down-right';
  import ArrowLeft from '@lucide/svelte/icons/arrow-left';
  import Plus from '@lucide/svelte/icons/plus';
  import X from '@lucide/svelte/icons/x';
  import MessagesSquare from '@lucide/svelte/icons/messages-square';
  import Zap from '@lucide/svelte/icons/zap';
  import ShieldCheck from '@lucide/svelte/icons/shield-check';
  import TurnActivity from './TurnActivity.svelte';
  import type { Workspace } from './workspace.svelte';
  import Ocean from './Ocean.svelte';
  import Butterfly from './Butterfly.svelte';
  import Mark from './Mark.svelte';
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Badge } from '#lib/components/ui/badge/index.ts';
  import * as InputGroup from '#lib/components/ui/input-group/index.ts';
  import * as Empty from '#lib/components/ui/empty/index.ts';
  import ListRow from '#lib/components/ListRow.svelte';
  import { cn } from '#lib/utils.ts';

  let { ui }: { ui: Workspace } = $props();
  let greeting = $state('Welcome back');
  let history = $state(false);
  let attach = $state<HTMLInputElement>()!;
  let file = $state('');
  let messages = $state<HTMLDivElement>()!;
  const home = $derived(ui.view === 'Home');
  const entry =
    'flex w-full cursor-pointer items-center gap-3 rounded-lg px-0.5 py-2 text-left text-sm font-[450] tracking-tight transition-colors hover:bg-muted/40 sm:py-2.5';
  const meta = 'mt-1 block text-xs font-normal text-muted-foreground';
  const quiet = 'my-2.5 text-muted-foreground';
  const coordinatorName = $derived(ui.data.coordinatorName || 'Shorekeeper');
  const unloadedText = $derived(ui.loadError ? 'Unavailable until the local API responds.' : 'Loading…');
  const canCompose = $derived(
    ui.isHttp ? Boolean(ui.data.coordinatorConfigured) && !ui.sending : ui.data.online,
  );
  const placeholder = $derived(
    !ui.isHttp
      ? ui.data.online
        ? `Ask ${coordinatorName} anything…`
        : `${coordinatorName} is offline`
      : !ui.data.coordinatorConfigured
        ? `${coordinatorName} is not connected to this installation`
        : ui.data.online
          ? `Ask ${coordinatorName} anything…`
          : `${coordinatorName} is unreachable · messages wait until it is back`,
  );
  const ownerGreeting = $derived(ui.isHttp ? (ui.ownerName ? ', ' + ui.ownerName : '') : ', Zaroc');
  function replyLabel(adapter: string | null | undefined) {
    if (!ui.isHttp) return 'Simulated reply';
    if (adapter === 'fixture') return 'Fixture transcript';
    if (adapter === 'fake') return 'Test coordinator · not live';
    return '';
  }
  const linkedDecision = $derived(
    ui.data.pending.find((d) => d.key === ui.chat.id || d.threadId === ui.chat.id),
  );

  onMount(() => {
    const hour = new Date().getHours();
    greeting = hour < 5 || hour >= 18 ? 'Good evening' : hour < 12 ? 'Good morning' : 'Good afternoon';
  });

  function send() {
    if (!ui.chat.draft.trim()) return;
    if (file) {
      ui.chat.draft += '\n[Attachment name only: ' + file + ']';
      file = '';
    }
    ui.send();
    history = false;
  }

  $effect(() => {
    if (!home && ui.chat?.turns.length)
      tick().then(() => {
        if (messages) messages.scrollTop = messages.scrollHeight;
      });
  });
</script>

<div
  class={cn(
    'relative isolate flex min-h-full justify-center',
    home
      ? 'items-center overflow-clip px-5 pt-2.5 pb-20 sm:px-6 sm:pb-[max(90px,13vh)]'
      : 'px-4 py-[4vh] sm:px-6',
  )}
>
  {#if home && ui.data.showWaves}<Ocean />{/if}
  <div class={cn('z-[1] w-full min-w-0', home ? 'max-w-170' : 'flex max-w-180 flex-col')}>
    {#if home}
      <Butterfly />
      <h1
        class="mt-1.5 mb-6 text-center text-[clamp(28px,3vw,38px)] leading-[1.15] font-[490] tracking-[-0.04em] sm:mt-3.5 sm:mb-8"
      >
        {greeting}{ownerGreeting}<span class="text-primary">.</span>
      </h1>
    {:else}
      <div class="flex items-center gap-2 border-b border-border/60 pb-3">
        <Button variant="ghost" size="icon" aria-label="Return Home" onclick={() => ui.go('Home')}>
          <ArrowLeft />
        </Button>
        <h2 class="min-w-0 truncate text-[19px]">{ui.chat.title}</h2>
        {#if ui.chat.autoApprove}<Badge variant="warning"><Zap />Autonomous</Badge>{/if}
        <Button
          variant="outline"
          class="ml-auto"
          aria-pressed={history}
          onclick={() => (history = !history)}
        >
          <History />History
        </Button>
      </div>
      {#if history}
        <div class="h-[calc(100dvh-360px)] min-h-60 overflow-auto px-1.5 py-4">
          {#each ui.data.threads as t}<ListRow
              onclick={() => {
                ui.go('Conversation', t.id);
                history = false;
              }}
            >
              <MessagesSquare class="text-muted-foreground" />{t.title}<small class="ml-auto">
                {t.archived ? 'Archived' : t.turns.length + ' turns'}
              </small>
            </ListRow>{/each}
        </div>
      {:else}
        <div
          class="flex h-[calc(100dvh-360px)] min-h-60 flex-col gap-1 overflow-auto px-1.5 py-4"
          bind:this={messages}
          role="log"
          aria-label={'Conversation with ' + coordinatorName}
        >
          {#if linkedDecision}
            <Button variant="outline" class="self-start" onclick={() => ui.inbox(linkedDecision.key)}>
              Return to decision<ChevronRight />
            </Button>
          {/if}
          {#each ui.chat.turns as turn}
            {#if turn.text}
              <div
                class="mt-5 mb-1 ml-auto w-fit max-w-[85%] rounded-2xl rounded-br-sm border border-ocean-800 bg-ocean-900 px-4 py-2.5 whitespace-pre-wrap text-ocean-50 [overflow-wrap:anywhere]"
              >
                {turn.text}
              </div>
              {#if turn.state === 'queued'}
                <small class="ml-auto text-xs text-muted-foreground" role="status">
                  Waiting to send{turn.error ? ' · ' + turn.error : ''}
                </small>
              {:else if turn.state === 'delivering' && turn.approvals?.some((a) => a.state === 'pending')}
                <small class="ml-auto flex items-center gap-1.5 text-xs text-warning" role="status">
                  <span class="size-1.5 rounded-full bg-warning"></span>{coordinatorName} is waiting for your
                  approval
                </small>
              {:else if turn.state === 'delivering'}
                <small
                  class="ml-auto flex items-center gap-1.5 text-xs text-muted-foreground"
                  role="status"
                >
                  <span class="size-1.5 animate-pulse rounded-full bg-primary"></span>{coordinatorName} is
                  working on it…
                </small>
              {:else if turn.state === 'failed'}
                <div class="ml-auto flex items-center gap-2 text-destructive" role="alert">
                  <small class="text-xs">
                    Not delivered · {turn.error || 'The coordinator did not answer.'}
                  </small>
                  {#if !ui.chat.archived}<Button
                      variant="link"
                      size="xs"
                      onclick={() => ui.retryMessage(turn)}
                    >
                      Retry
                    </Button>{/if}
                </div>
              {/if}
            {/if}
            <TurnActivity {ui} {turn} name={coordinatorName} />
            {#if turn.reply}
              <div class="mt-4 flex items-start gap-3">
                <span
                  class="grid size-8 flex-none place-items-center rounded-full border border-border bg-card"
                  aria-hidden="true"
                >
                  <Butterfly mini />
                </span>
                <div class="min-w-0 flex-1">
                  <div class="flex flex-wrap items-center gap-2">
                    <b class="text-[13px] font-semibold">{coordinatorName}</b>
                    {#if replyLabel(turn.replyAdapter)}<Badge variant="mauve">
                        {replyLabel(turn.replyAdapter)}
                      </Badge>{/if}
                  </div>
                  <p
                    class="reply mt-1.5 text-[15px] leading-relaxed whitespace-pre-wrap text-foreground"
                  >
                    {turn.reply}
                  </p>
                </div>
              </div>
            {/if}
            <div class="flex flex-wrap items-center gap-0.5 pl-11 text-muted-foreground">
              {#if !ui.isHttp || (turn.id && turn.reply)}
                <Button variant="ghost" size="xs" onclick={() => ui.continueInThread(turn)}>
                  <CornerDownRight />Continue in thread
                </Button>
              {/if}
              <Button
                variant="ghost"
                size="xs"
                onclick={() => {
                  ui.issueDraft = turn.text;
                  ui.drawer = 'New issue';
                }}
              >
                <Plus />Create issue
              </Button>
              <Button
                variant="ghost"
                size="xs"
                onclick={() => ui.inbox(linkedDecision ? linkedDecision.key : '')}
              >
                View inbox
              </Button>
            </div>
          {:else}
            <Empty.Root class="flex-none">
              <Empty.Header>
                <Empty.Media variant="icon"><MessagesSquare /></Empty.Media>
                <Empty.Title>Start a conversation</Empty.Title>
                <Empty.Description>
                  Ask what’s ready for review, or check which issues are blocked.
                </Empty.Description>
              </Empty.Header>
            </Empty.Root>
          {/each}
        </div>
      {/if}
    {/if}
    {#if !ui.chat.archived}
      <InputGroup.Root
        class="rounded-2xl border-neutral-600 bg-linear-to-br from-neutral-800/95 to-neutral-900/95 shadow-[0_12px_40px_rgb(0_0_0/0.2)] has-[[data-slot=input-group-control]:focus-visible]:border-ocean-500 dark:bg-transparent"
      >
        <InputGroup.Textarea
          rows={2}
          class="min-h-14 px-4 pt-4 text-base"
          aria-label={'Message ' + coordinatorName}
          disabled={!canCompose}
          {placeholder}
          bind:value={ui.chat.draft}
          onkeydown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
              e.preventDefault();
              send();
            }
          }}
        />
        <InputGroup.Addon align="block-end" class="flex-wrap gap-1 px-2.5 pb-2.5">
          {#if file}<Button
              variant="link"
              size="xs"
              class="w-full justify-start"
              onclick={() => (file = '')}
            >
              {file} · name only<X />
            </Button>{/if}
          <input
            hidden
            type="file"
            bind:this={attach}
            onchange={() => {
              file = attach.files?.[0]?.name || '';
              attach.value = '';
            }}
          />
          <InputGroup.Button
            size="icon-sm"
            aria-label="Attach a file name"
            onclick={() => attach.click()}
          >
            <Paperclip />
          </InputGroup.Button>
          <span class="mx-1 h-4 w-px bg-border"></span>
          <label
            class="relative flex max-w-[56%] cursor-pointer items-center gap-2 overflow-hidden rounded-md px-2 py-1.5 text-[13px] whitespace-nowrap text-muted-foreground hover:bg-muted/60 hover:text-foreground focus-within:outline-2 focus-within:outline-ring"
          >
            <Layers class="size-3.5" /><span class="truncate">
              {ui.data.projects.find((p) => p.key === ui.data.context)?.name || 'All projects'}
            </span><ChevronDown class="size-3.5" />
            <select
              class="absolute inset-0 cursor-pointer opacity-0"
              aria-label="Project context"
              bind:value={ui.data.context}
            >
              <option value="">All projects</option>{#each ui.data.projects as p}<option value={p.key}>
                  {p.name}
                </option>{/each}
            </select>
          </label>
          {#if !ui.isHttp || ui.data.coordinatorConfigured}<InputGroup.Button
              size="sm"
              class={cn(
                'gap-1.5 px-2 text-[13px]',
                ui.chat.autoApprove ? 'text-warning' : 'text-muted-foreground',
              )}
              aria-pressed={Boolean(ui.chat.autoApprove)}
              title={ui.chat.autoApprove
                ? `${coordinatorName} runs commands without asking in this conversation (its hard safety blocks still apply). Click to ask first again.`
                : `${coordinatorName} asks before risky commands. Click to let it work on its own in this conversation.`}
              onclick={() => ui.setAutonomy(!ui.chat.autoApprove)}
            >
              {#if ui.chat.autoApprove}<Zap class="size-3.5" />Autonomous{:else}<ShieldCheck
                  class="size-3.5"
                />Ask first{/if}
            </InputGroup.Button>{/if}
          {#if home && ui.chat.turns.length}<InputGroup.Button
              size="icon-sm"
              class="ml-auto"
              aria-label="Resume conversation"
              onclick={() => ui.go('Conversation')}
            >
              <History />
            </InputGroup.Button>{/if}
          <InputGroup.Button
            size="icon-sm"
            variant="default"
            class={cn(
              'rounded-[11px] shadow-[0_1px_9px_color-mix(in_oklab,var(--color-ocean-500)_25%,transparent)]',
              (!home || !ui.chat.turns.length) && 'ml-auto',
            )}
            aria-label="Send message"
            disabled={!canCompose}
            onclick={send}
          >
            <ArrowUp class="size-5" />
          </InputGroup.Button>
        </InputGroup.Addon>
      </InputGroup.Root>
    {:else}<Button variant="outline" onclick={() => ui.go('Home')}>
        Return to primary conversation
      </Button>{/if}
    {#if home}
      <div class="mx-0.5 mt-6 grid grid-cols-1 gap-5 sm:mx-1.5 sm:mt-9 sm:grid-cols-2 sm:gap-12">
        {#each [{ label: 'Recent artifacts', open: () => ui.go('Artifacts'), count: 0 }, { label: 'Pending', open: () => ui.inbox(), count: ui.pending.length }] as column, n}
          <section class="min-w-0">
            <button
              class="mb-1.5 flex w-full cursor-pointer items-center gap-2 border-b border-border/70 px-0.5 pb-3 text-sm font-semibold tracking-tight hover:text-white"
              onclick={column.open}
            >
              {column.label}
              {#if column.count}<Badge variant="secondary">{column.count}</Badge>{/if}
              <ChevronRight class="ml-auto size-4 text-muted-foreground" />
            </button>
            {#if n === 0}
              {#each ui.outputs.slice(0, 2) as i}
                <button class={entry} onclick={() => ui.review(i.key)}>
                  <Mark kind={i.type} /><span class="min-w-0">
                    {i.artifact}<small class={meta}>
                      {ui.projectFor(i.key).name} <em class="mx-0.5 not-italic">·</em> v{i.revisions
                        .length}
                    </small>
                  </span>
                </button>
              {:else}<p class={quiet}>{ui.unloaded ? unloadedText : 'No artifacts yet.'}</p>{/each}
            {:else}
              {#each ui.pending.slice(0, 2) as d}
                <button class={entry} onclick={() => ui.inbox(d.id ?? d.key)}>
                  <Mark kind={d.key} /><span class="min-w-0">
                    {d.title}<small class={meta}>
                      {d.context} <em class="mx-0.5 not-italic">·</em> Iteration {d.iteration}
                    </small>
                  </span>
                </button>
              {:else}<p class={quiet}>{ui.unloaded ? unloadedText : 'You’re all caught up.'}</p>{/each}
            {/if}
          </section>
        {/each}
      </div>
    {/if}
  </div>
</div>
