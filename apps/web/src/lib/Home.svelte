<script lang="ts">
  import { onMount, tick } from 'svelte';
  import {
    ChevronRight,
    ChevronDown,
    ArrowUp,
    Paperclip,
    Layers,
    History,
    CornerDownRight,
    ArrowLeft,
    Plus,
    X,
  } from '@lucide/svelte';
  import type { Workspace } from './workspace.svelte';
  import Ocean from './Ocean.svelte';
  import Butterfly from './Butterfly.svelte';
  import Mark from './Mark.svelte';

  let { ui }: { ui: Workspace } = $props();
  let greeting = $state('Welcome back');
  let history = $state(false);
  let attach = $state<HTMLInputElement>()!;
  let file = $state('');
  let messages = $state<HTMLDivElement>()!;
  const home = $derived(ui.view === 'Home');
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

<div class:landing={home} class="center">
  {#if home && ui.data.showWaves}<Ocean />{/if}
  <div class="hub">
    {#if home}
      <Butterfly />
      <h1>{greeting}{ownerGreeting}<span>.</span></h1>
    {:else}
      <div class="row">
        <button class="icon" aria-label="Return Home" onclick={() => ui.go('Home')}>
          <ArrowLeft />
        </button>
        <h2>{ui.chat.title}</h2>
        <button class="secondary push" onclick={() => (history = !history)}><History />History</button>
      </div>
      {#if history}
        <div class="stack history">
          {#each ui.data.threads as t}<button
              class="line"
              onclick={() => {
                ui.go('Conversation', t.id);
                history = false;
              }}
            >
              {t.title}<small class="push">{t.archived ? 'Archived' : t.turns.length + ' turns'}</small>
            </button>{/each}
        </div>
      {:else}
        <div class="messages" bind:this={messages}>
          {#if linkedDecision}
            <button class="secondary" onclick={() => ui.inbox(linkedDecision.key)}>
              Return to decision<ChevronRight />
            </button>
          {/if}
          {#each ui.chat.turns as turn}
            {#if turn.text}
              <div class="bubble">{turn.text}</div>
              {#if turn.state === 'queued'}
                <small class="delivery" role="status">
                  Waiting to send{turn.error ? ' · ' + turn.error : ''}
                </small>
              {:else if turn.state === 'delivering'}
                <small class="delivery" role="status">{coordinatorName} is working on it…</small>
              {:else if turn.state === 'failed'}
                <div class="row delivery failed" role="alert">
                  <small>Not delivered · {turn.error || 'The coordinator did not answer.'}</small>
                  {#if !ui.chat.archived}<button class="link" onclick={() => ui.retryMessage(turn)}>
                      Retry
                    </button>{/if}
                </div>
              {/if}
            {/if}
            {#if turn.reply}
              <div class="row">
                <Butterfly mini /><b>{coordinatorName}</b>{#if replyLabel(turn.replyAdapter)}<small>
                    {replyLabel(turn.replyAdapter)}
                  </small>{/if}
              </div>
              <p class="reply">{turn.reply}</p>
            {/if}
            <div class="row wrap">
              {#if !ui.isHttp || (turn.id && turn.reply)}
                <button class="link" onclick={() => ui.continueInThread(turn)}>
                  <CornerDownRight />Continue in thread
                </button>
              {/if}
              <button
                class="link"
                onclick={() => {
                  ui.issueDraft = turn.text;
                  ui.drawer = 'New issue';
                }}
              >
                <Plus />Create issue
              </button>
              <button class="link" onclick={() => ui.inbox(linkedDecision ? linkedDecision.key : '')}>
                View inbox
              </button>
            </div>
          {:else}<p>Ask what’s ready for review, or check which issues are blocked.</p>{/each}
        </div>
      {/if}
    {/if}
    {#if !ui.chat.archived}
      <div class="composer">
        <textarea
          rows="2"
          aria-label={'Message ' + coordinatorName}
          disabled={!canCompose}
          {placeholder}
          bind:value={ui.chat.draft}
          onkeydown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
              e.preventDefault();
              send();
            }
          }}></textarea>
        {#if file}<button class="link" onclick={() => (file = '')}>{file} · name only<X /></button>{/if}
        <div class="row compose-actions">
          <input
            hidden
            type="file"
            bind:this={attach}
            onchange={() => {
              file = attach.files?.[0]?.name || '';
              attach.value = '';
            }}
          />
          <button class="icon" aria-label="Attach a file name" onclick={() => attach.click()}>
            <Paperclip size={18} />
          </button>
          <span class="divider"></span>
          <label class="picker">
            <Layers size={15} />{ui.data.projects.find((p) => p.key === ui.data.context)?.name ||
              'All projects'}<ChevronDown size={13} />
            <select aria-label="Project context" bind:value={ui.data.context}>
              <option value="">All projects</option>{#each ui.data.projects as p}<option value={p.key}>
                  {p.name}
                </option>{/each}
            </select>
          </label>
          {#if home && ui.chat.turns.length}<button
              class="icon push"
              aria-label="Resume conversation"
              onclick={() => ui.go('Conversation')}
            >
              <History />
            </button>{/if}
          <button
            class="send"
            class:push={!home || !ui.chat.turns.length}
            aria-label="Send message"
            disabled={!canCompose}
            onclick={send}
          >
            <ArrowUp size={21} />
          </button>
        </div>
      </div>
    {:else}<button class="secondary" onclick={() => ui.go('Home')}>
        Return to primary conversation
      </button>{/if}
    {#if home}
      <div class="recents">
        <section>
          <button class="row caption" onclick={() => ui.go('Artifacts')}>
            Recent artifacts<ChevronRight />
          </button>
          {#each ui.outputs.slice(0, 2) as i}
            <button class="entry" onclick={() => ui.review(i.key)}>
              <Mark kind={i.type} /><span>
                {i.artifact}<small>{ui.projectFor(i.key).name} <em>·</em> v{i.revisions.length}</small>
              </span>
            </button>
          {:else}<p>{ui.unloaded ? unloadedText : 'No artifacts yet.'}</p>{/each}
        </section>
        <section>
          <button class="row caption" onclick={() => ui.inbox()}>
            Pending {#if ui.pending.length}<span>{ui.pending.length}</span>{/if}<ChevronRight />
          </button>
          {#each ui.pending.slice(0, 2) as d}
            <button class="entry" onclick={() => ui.inbox(d.id ?? d.key)}>
              <Mark kind={d.key} /><span>
                {d.title}<small>{d.context} <em>·</em> Iteration {d.iteration}</small>
              </span>
            </button>
          {:else}<p>{ui.unloaded ? unloadedText : 'You’re all caught up.'}</p>{/each}
        </section>
      </div>
    {/if}
  </div>
</div>

<style>
  .delivery {
    display: block;
    color: var(--muted);
    margin: -4px 0 10px auto;
    text-align: right;
  }
  .delivery.failed {
    justify-content: flex-end;
    color: #ff9b9b;
  }
  .reply {
    white-space: pre-wrap;
  }
  .center {
    position: relative;
    display: flex;
    justify-content: center;
    min-height: 100%;
    padding: 4vh 24px;
    isolation: isolate;
  }
  .landing {
    overflow: clip;
    align-items: center;
    padding: 10px 24px max(90px, 13vh);
  }
  .hub {
    width: min(100%, 680px);
    z-index: 1;
    min-width: 0;
  }
  .landing h1 {
    font-size: clamp(28px, 3vw, 38px);
    font-weight: 490;
    line-height: 1.15;
    letter-spacing: -1.55px;
    text-align: center;
    margin: 14px 0 32px;
  }
  h1 span {
    color: var(--blue);
  }
  .composer {
    background: linear-gradient(110deg, #161f2bfa, #111925fa);
    border: 1px solid #354558;
    border-radius: 20px;
    box-shadow:
      0 12px 40px #0003,
      inset 0 1px #ffffff06;
    padding: 20px 15px 13px;
  }
  .composer:focus-within {
    border-color: #6495bf;
    box-shadow: 0 0 0 3px #79baff0a;
  }
  .composer textarea {
    border: 0;
    outline: none;
    background: none;
    display: block;
    padding: 0 6px;
    resize: none;
    font-size: 16px;
    min-height: 54px;
  }
  .compose-actions {
    gap: 10px;
    color: #a6b5c7;
    margin-top: 8px;
  }
  .picker {
    position: relative;
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 13px;
    margin: 0;
    padding: 7px;
    max-width: 56%;
    overflow: hidden;
    white-space: nowrap;
    color: inherit;
  }
  .picker select {
    position: absolute;
    inset: 0;
    opacity: 0;
    cursor: pointer;
  }
  .picker:focus-within {
    outline: 2px solid var(--blue);
  }
  .send {
    background: var(--blue);
    color: #082239;
    height: 36px;
    width: 36px;
    border-radius: 11px;
    box-shadow: 0 1px 9px #549cff24;
  }
  .send:hover {
    background: #c9ebff;
    color: #081529;
  }
  .recents {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 48px;
    margin: 36px 6px 0;
  }
  .recents section {
    min-width: 0;
  }
  .caption {
    width: 100%;
    font-size: 14px;
    font-weight: 550;
    letter-spacing: -0.25px;
    gap: 8px;
    padding: 4px 2px 12px;
    border-bottom: 1px solid #ffffff12;
    border-radius: 0;
    margin-bottom: 6px;
  }
  .caption span {
    font-size: 11px;
    background: #1f2936;
    color: #b9c9d9;
    padding: 2px 6px;
    border-radius: 6px;
  }
  .caption :global(svg) {
    margin-left: auto;
    color: #8291a3;
    width: 15px;
  }
  .entry {
    display: flex;
    justify-content: flex-start;
    padding: 10px 2px;
    width: 100%;
    text-align: left;
    gap: 12px;
    font-size: 14px;
    font-weight: 450;
    letter-spacing: -0.16px;
  }
  .entry small {
    display: block;
    font-size: 12px;
    margin-top: 5px;
    font-weight: 400;
  }
  em {
    margin: 0 3px;
  }
  .messages,
  .history {
    height: calc(100dvh - 360px);
    min-height: 240px;
    overflow: auto;
    padding: 16px 6px;
  }
  .bubble {
    white-space: pre-wrap;
    margin: 20px 0 24px auto;
    background: #1a293a;
    border-radius: 16px 16px 4px 16px;
    padding: 12px 16px;
    width: fit-content;
    max-width: 85%;
    overflow-wrap: anywhere;
  }
  .messages p {
    white-space: pre-wrap;
    color: var(--text);
    font-size: 15px;
  }
  @media (max-width: 620px) {
    .landing {
      padding: 10px 20px 80px;
    }
    .recents {
      grid-template-columns: 1fr;
      gap: 18px;
      margin: 22px 2px 0;
    }
    .entry {
      padding: 7px 2px;
    }
    .landing h1 {
      margin: 6px 0 24px;
    }
    .landing :global(svg:not(.lucide)) {
      max-width: 100%;
    }
    .compose-actions {
      gap: 4px;
    }
  }
</style>
