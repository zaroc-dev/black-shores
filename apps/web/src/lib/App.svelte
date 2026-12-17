<script lang="ts">
  import './theme.css';
  import { onMount, untrack } from 'svelte';
  import {
    PanelLeft,
    Inbox,
    House,
    MessageCircle,
    SquareCheck,
    Shapes,
    Layers,
    Bot,
    Blocks,
    BookOpen,
    Zap,
    Server,
    Box,
    Cable,
    KeyRound,
    Settings,
    X,
    Menu,
    Search,
    Command,
    ChevronRight,
  } from '@lucide/svelte';
  import type { DataSource } from './dataSource';
  import { Workspace, storageKey } from './workspace.svelte';
  import Home from './Home.svelte';
  import Board from './Board.svelte';
  import Gallery from './Gallery.svelte';
  import Review from './Review.svelte';
  import Decisions from './Decisions.svelte';
  import Directory from './Directory.svelte';
  import Editor from './Editor.svelte';

  let { source, ownerName = '' }: { source?: DataSource; ownerName?: string } = $props();
  const ui = new Workspace(untrack(() => source));
  $effect(() => {
    ui.ownerName = ownerName;
  });
  let loaded = $state(false);
  let dialog: HTMLDialogElement;
  let query = $state('');
  let saved = '';
  let before = '';
  const groups = [
    {
      title: '',
      items: {
        Home: House,
        Inbox,
        Shorekeeper: MessageCircle,
        'My issues': SquareCheck,
        Artifacts: Shapes,
      },
    },
    { title: 'Projects', items: { Projects: Layers } },
    {
      title: 'Intelligence',
      items: { Agents: Bot, Skills: Blocks, Knowledge: BookOpen, Automations: Zap },
    },
    {
      title: 'Infrastructure',
      items: { Workers: Server, Environments: Box, Integrations: Cable, Credentials: KeyRound },
    },
  ];
  const home = $derived(ui.view === 'Home');
  const coordinatorLabel = $derived(ui.data.coordinatorName || 'Shorekeeper');

  onMount(() => {
    if (!ui.isHttp) {
      try {
        saved = localStorage.getItem(storageKey) || '';
        if (saved) ui.attachLocal(JSON.parse(saved));
      } catch {
        ui.toast('Storage unavailable. Changes last for this session.');
      }
      ui.route();
    }
    loaded = true;
    void ui.init();
    return () => ui.destroy();
  });

  $effect(() => {
    if (ui.isHttp || !loaded || ui.stale) return;
    const json = JSON.stringify(ui.data);
    try {
      const latest = localStorage.getItem(storageKey) || '';
      if (latest !== saved) {
        ui.stale = true;
        return;
      }
      if (json !== saved) {
        localStorage.setItem(storageKey, json);
        saved = json;
      }
    } catch {
      ui.toast('Session only · Browser storage unavailable');
    }
  });

  $effect(() => {
    if (ui.drawer || ui.stale) {
      if (!dialog.open) dialog.showModal();
      if (before !== ui.drawer) dialog.scrollTop = 0;
    } else dialog.close();
    before = ui.drawer;
  });

  function keys(e: KeyboardEvent) {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      query = '';
      ui.drawer = 'Search';
    }
    if (e.key === 'Escape' && !ui.drawer) ui.nav = false;
  }
</script>

<svelte:head>
  <title
    >{home
      ? 'Black Shores'
      : (ui.view === 'Project' ? ui.current.name : ui.view) + ' · Black Shores'}</title
  >
</svelte:head>
<svelte:window
  onhashchange={() => ui.route()}
  onkeydown={keys}
  onstorage={(e) => {
    if (!ui.isHttp && e.key === storageKey && e.newValue !== saved) ui.stale = true;
  }}
/>
<div class="shell">
  {#if ui.nav}
    <button aria-label="Dismiss navigation" class="shade" onclick={() => (ui.nav = false)}></button>
    <aside>
      <div class="brand">
        <button aria-label="Collapse navigation" class="icon" onclick={() => (ui.nav = false)}>
          <PanelLeft />
        </button>Black Shores
      </div>
      <nav>
        {#each groups as group}
          {#if group.title}<div class="eyebrow">{group.title}</div>{/if}
          {#each Object.entries(group.items) as [name, Icon]}
            <button
              class:chosen={ui.view === name || (name === 'Shorekeeper' && ui.view === 'Conversation')}
              onclick={() => ui.go(name)}
            >
              <Icon />{name === 'Projects'
                ? 'All projects'
                : name === 'Shorekeeper'
                  ? coordinatorLabel
                  : name}{#if name === 'Inbox'}<small class="push">
                  {ui.pending.length}
                </small>{/if}
            </button>
          {/each}
          {#if group.title === 'Projects'}
            {#each ui.data.projects.filter((p) => p.pinned && !p.archivedAt) as p, index}
              <button
                class:chosen={ui.view === 'Project' && ui.project === p.key}
                onclick={() => ui.go('Project', p.key)}
              >
                <span class={'project-dot c' + (index % 4)}></span>{p.name}
              </button>
            {/each}
          {/if}
        {/each}
      </nav>
      <button class="row settings" onclick={() => ui.go('Settings')}><Settings />Settings</button>
    </aside>
  {/if}
  <div class="surface" class:home>
    <header class="topbar">
      {#if !ui.nav}<div class="brand">
          <button class="icon" aria-label="Open navigation" onclick={() => (ui.nav = true)}>
            <Menu size={21} />
          </button><button onclick={() => ui.go('Home')}>Black Shores</button>
        </div>{/if}
      {#if !home}<div class="row breadcrumb">
          <ChevronRight size={14} />{ui.view === 'Project'
            ? ui.current.name
            : ui.view === 'Conversation'
              ? coordinatorLabel
              : ui.view}
        </div>{/if}
      <div class="row push controls">
        {#if !home}<button
            aria-label="Search"
            class="icon"
            onclick={() => {
              query = '';
              ui.drawer = 'Search';
            }}
          >
            <Search />
          </button>{/if}
        <button
          class="icon inbox"
          aria-label={'Inbox, ' + ui.pending.length + ' pending'}
          onclick={() => ui.inbox()}
        >
          <Inbox size={20} />{#if ui.pending.length}<i></i>{/if}
        </button>
        <span class="divider"></span><button
          aria-label="Personal settings"
          class="user"
          onclick={() => ui.go('Settings')}
        >
          Z
        </button>
      </div>
    </header>
    <main>
      {#if ui.isHttp && ui.loadError}
        <div class="banner" role="alert">
          <span>{ui.loadError}</span>
          <button class="secondary push" disabled={ui.loading} onclick={() => ui.init()}>
            {ui.loading ? 'Retrying…' : 'Retry'}
          </button>
        </div>
      {:else if ui.isHttp && ui.loading}
        <div class="banner info" role="status">Loading workspace from the local API…</div>
      {:else if ui.conflict && !ui.drawer}
        <div class="banner" role="alert">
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
      {#if home || ui.view === 'Conversation'}<Home {ui} />
      {:else if ui.view === 'Project' || ui.view === 'My issues'}<Board {ui} />
      {:else if ui.view === 'Artifacts'}<section class="page">
          <Gallery {ui} />
        </section>
      {:else}{#key ui.view}<Directory {ui} />{/key}{/if}
    </main>
    {#if home}<footer>
        <button onclick={() => ui.go('Settings')}>
          <span class="light"></span>{ui.isHttp ? 'Local API · ' + ui.ready : 'Local prototype'}
        </button><button
          onclick={() => {
            query = '';
            ui.drawer = 'Search';
          }}
          aria-label="Search workspace"
        >
          <Search size={14} />Search <kbd><Command size={11} /> K</kbd>
        </button>
      </footer>{/if}
  </div>
</div>
<dialog
  bind:this={dialog}
  aria-label={ui.drawer || 'Refresh required'}
  class:side={['Inbox', 'Review'].includes(ui.drawer)}
  class:review={ui.drawer === 'Review'}
  oncancel={(e) => {
    e.preventDefault();
    ui.drawer = '';
  }}
  onclick={(e) => {
    if (e.target === dialog && !ui.stale) ui.drawer = '';
  }}
>
  <div class="dialog-body">
    {#if ui.stale}<h2>This workspace changed in another tab</h2>
      <p>Reload the latest version before continuing.</p>
      <button class="primary" onclick={() => location.reload()}>Reload workspace</button>
    {:else if ui.drawer}
      <div class="row dialog-heading">
        <h2>{ui.drawer === 'Review' ? ui.item : ui.drawer}</h2>
        <button class="icon push" aria-label="Close panel" onclick={() => (ui.drawer = '')}>
          <X />
        </button>
      </div>
      {#if ui.drawer === 'Inbox'}<Decisions {ui} />
      {:else if ui.drawer === 'Review'}{#key ui.item}<Review {ui} />{/key}
      {:else if ui.drawer === 'Search'}
        <input
          type="search"
          placeholder="Find an issue, project or page…"
          aria-label="Search workspace"
          bind:value={query}
        />
        <div class="results">
          {#each ui.data.projects.filter((p) => p.name.toLowerCase().includes(query.toLowerCase())) as p}
            <button class="line" onclick={() => ui.go('Project', p.key)}>
              <Layers />{p.name}<small class="push">Project</small>
            </button>
          {/each}
          {#each ui.data.issues.filter((i) => (i.key + ' ' + i.title + ' ' + i.artifact)
              .toLowerCase()
              .includes(query.toLowerCase())) as i}
            <button class="line" onclick={() => ui.review(i.key)}>
              <small>{i.key}</small>{i.title}
            </button>
          {/each}
          {#each [...groups.flatMap((g) => Object.keys(g.items)), 'Settings'].filter((n) => n
              .toLowerCase()
              .includes(query.toLowerCase())) as n}
            <button class="line" onclick={() => ui.go(n)}><ChevronRight />{n}</button>
          {/each}
        </div>
      {:else}{#key ui.drawer}<Editor {ui} />{/key}{/if}
    {/if}
  </div>
</dialog>
{#if ui.notice}<div class="toast" role="status">{ui.notice}</div>{/if}

<style>
  .banner {
    display: flex;
    align-items: center;
    gap: 12px;
    margin: 14px clamp(16px, 3vw, 54px) 0;
    padding: 12px 16px;
    border-radius: 12px;
    border: 1px solid #6b4e2b;
    background: #281f16;
    color: #ffe3ba;
    font-size: 13px;
  }
  .banner.info {
    border-color: var(--line);
    background: transparent;
    color: var(--text);
  }
</style>
