<script lang="ts">
  import './theme.css';
  import { onMount, untrack } from 'svelte';
  import PanelLeft from '@lucide/svelte/icons/panel-left';
  import Inbox from '@lucide/svelte/icons/inbox';
  import House from '@lucide/svelte/icons/house';
  import MessageCircle from '@lucide/svelte/icons/message-circle';
  import SquareCheck from '@lucide/svelte/icons/square-check';
  import Shapes from '@lucide/svelte/icons/shapes';
  import Layers from '@lucide/svelte/icons/layers';
  import Bot from '@lucide/svelte/icons/bot';
  import Blocks from '@lucide/svelte/icons/blocks';
  import BookOpen from '@lucide/svelte/icons/book-open';
  import Zap from '@lucide/svelte/icons/zap';
  import Server from '@lucide/svelte/icons/server';
  import Box from '@lucide/svelte/icons/box';
  import Cable from '@lucide/svelte/icons/cable';
  import KeyRound from '@lucide/svelte/icons/key-round';
  import Settings from '@lucide/svelte/icons/settings';
  import X from '@lucide/svelte/icons/x';
  import Menu from '@lucide/svelte/icons/menu';
  import Search from '@lucide/svelte/icons/search';
  import Command from '@lucide/svelte/icons/command';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import type { DataSource } from './dataSource';
  import { Workspace, storageKey } from './workspace.svelte';
  import Home from './Home.svelte';
  import Board from './Board.svelte';
  import Gallery from './Gallery.svelte';
  import Review from './Review.svelte';
  import Decisions from './Decisions.svelte';
  import Directory from './Directory.svelte';
  import Editor from './Editor.svelte';
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Input } from '#lib/components/ui/input/index.ts';
  import { Kbd } from '#lib/components/ui/kbd/index.ts';
  import * as Dialog from '#lib/components/ui/dialog/index.ts';
  import * as Sheet from '#lib/components/ui/sheet/index.ts';
  import ListRow from '#lib/components/ListRow.svelte';
  import { cn } from '#lib/utils.ts';
  import { page } from './styles';

  let { source, ownerName = '' }: { source?: DataSource; ownerName?: string } = $props();
  const ui = new Workspace(untrack(() => source));
  $effect(() => {
    ui.ownerName = ownerName;
  });
  let loaded = $state(false);
  let sheetPanel = $state<HTMLElement | null>(null);
  let dialogPanel = $state<HTMLElement | null>(null);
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
  const navItem =
    'flex w-full cursor-pointer items-center justify-start gap-3 rounded-md px-3 py-2 text-[13px] text-sidebar-foreground transition-colors hover:bg-muted/60 hover:text-foreground';
  const projectTones = ['bg-ocean-400', 'bg-amber-400', 'bg-green-400', 'bg-violet-400'];
  const banner =
    'mx-4 mt-3.5 flex items-center gap-3 rounded-xl border px-4 py-3 text-[13px] min-[900px]:mx-[clamp(16px,3vw,54px)]';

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

  // Inbox and issue review slide in from the right; forms, search and notices are centred.
  const side = $derived(['Inbox', 'Review'].includes(ui.drawer) && !ui.stale);
  const centred = $derived(ui.stale || (!!ui.drawer && !side));
  $effect(() => {
    if (before !== ui.drawer) for (const el of [sheetPanel, dialogPanel]) if (el) el.scrollTop = 0;
    before = ui.drawer;
  });
  function dismiss(open: boolean) {
    if (!open && !ui.stale) ui.drawer = '';
  }

  // The dialog closes on the same Escape before it reaches the window, so remember whether a
  // panel was open when the key went down (window capture runs before the dialog's handler).
  let escapeClosedPanel = false;
  function keysCapture(e: KeyboardEvent) {
    if (e.key === 'Escape') escapeClosedPanel = !!ui.drawer || ui.stale;
  }
  function keys(e: KeyboardEvent) {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      query = '';
      ui.drawer = 'Search';
    }
    // An Escape that closed a dialog must not also collapse the navigation.
    if (e.key === 'Escape' && !ui.drawer && !escapeClosedPanel) ui.nav = false;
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
  onkeydowncapture={keysCapture}
  onstorage={(e) => {
    if (!ui.isHttp && e.key === storageKey && e.newValue !== saved) ui.stale = true;
  }}
/>
<div class="flex h-dvh overflow-hidden">
  {#if ui.nav}
    <button
      aria-label="Dismiss navigation"
      class="fixed inset-0 z-40 bg-black/60 backdrop-blur-sm animate-in fade-in-0 min-[900px]:hidden"
      onclick={() => (ui.nav = false)}
    ></button>
    <aside
      class="fixed inset-y-0 left-0 z-50 flex w-62 flex-col border-r border-sidebar-border bg-sidebar px-3 pb-2.5 text-sidebar-foreground animate-in slide-in-from-left-8 fade-in-0 duration-200 min-[900px]:static min-[900px]:z-auto min-[900px]:w-58"
    >
      <div
        class="flex min-h-16 items-center gap-2 pl-1 text-base font-semibold tracking-tight text-foreground"
      >
        <Button
          variant="ghost"
          size="icon"
          aria-label="Collapse navigation"
          onclick={() => (ui.nav = false)}
        >
          <PanelLeft />
        </Button>Black Shores
      </div>
      <nav class="flex-1 overflow-auto">
        {#each groups as group}
          {#if group.title}<div
              class="mx-3 mt-5 mb-1.5 text-[11px] font-semibold tracking-wider text-muted-foreground uppercase"
            >
              {group.title}
            </div>{/if}
          {#each Object.entries(group.items) as [name, Icon]}
            {@const chosen = ui.view === name || (name === 'Shorekeeper' && ui.view === 'Conversation')}
            <button
              class={cn(
                navItem,
                chosen && 'chosen bg-selected text-selected-foreground hover:bg-selected',
              )}
              onclick={() => ui.go(name)}
            >
              <Icon />{name === 'Projects'
                ? 'All projects'
                : name === 'Shorekeeper'
                  ? coordinatorLabel
                  : name}{#if name === 'Inbox'}<small class="ml-auto text-xs text-muted-foreground">
                  {ui.pending.length}
                </small>{/if}
            </button>
          {/each}
          {#if group.title === 'Projects'}
            {#each ui.data.projects.filter((p) => p.pinned && !p.archivedAt) as p, index}
              {@const chosen = ui.view === 'Project' && ui.project === p.key}
              <button
                class={cn(
                  navItem,
                  chosen && 'chosen bg-selected text-selected-foreground hover:bg-selected',
                )}
                onclick={() => ui.go('Project', p.key)}
              >
                <span class={cn('mx-1 size-2 rounded-xs', projectTones[index % projectTones.length])}
                ></span>{p.name}
              </button>
            {/each}
          {/if}
        {/each}
      </nav>
      <button class={navItem} onclick={() => ui.go('Settings')}><Settings />Settings</button>
    </aside>
  {/if}
  <div
    class={cn(
      'relative flex min-w-0 flex-1 flex-col',
      home &&
        'bg-[radial-gradient(ellipse_at_50%_34%,color-mix(in_oklab,var(--color-ocean-900)_55%,transparent),transparent_56%),linear-gradient(180deg,var(--color-neutral-950),var(--color-neutral-950)_68%,var(--color-ocean-950))]',
    )}
  >
    <header
      class={cn(
        'flex h-16 flex-none items-center gap-2.5 px-4 min-[900px]:px-6',
        home ? 'h-14 sm:h-19 min-[900px]:px-8' : 'border-b border-border/60',
      )}
    >
      {#if !ui.nav}<div class="flex items-center gap-1 text-base font-semibold tracking-tight">
          <Button
            variant="ghost"
            size="icon"
            aria-label="Open navigation"
            onclick={() => (ui.nav = true)}
          >
            <Menu class="size-5" />
          </Button><button
            class="cursor-pointer rounded-md px-1.5 py-1 hover:text-white"
            onclick={() => ui.go('Home')}
          >
            Black Shores
          </button>
        </div>{/if}
      {#if !home}<div
          class="hidden items-center gap-2 text-[13px] text-muted-foreground min-[900px]:flex"
        >
          <ChevronRight class="size-3.5" />{ui.view === 'Project'
            ? ui.current.name
            : ui.view === 'Conversation'
              ? coordinatorLabel
              : ui.view}
        </div>{/if}
      <div class="ml-auto flex items-center gap-2.5 min-[900px]:gap-4">
        {#if !home}<Button
            variant="ghost"
            size="icon"
            aria-label="Search"
            onclick={() => {
              query = '';
              ui.drawer = 'Search';
            }}
          >
            <Search />
          </Button>{/if}
        <Button
          variant="ghost"
          size="icon"
          class="relative"
          aria-label={'Inbox, ' + ui.pending.length + ' pending'}
          onclick={() => ui.inbox()}
        >
          <Inbox class="size-5" />{#if ui.pending.length}<i
              class="absolute top-1 right-1 size-1.75 rounded-full bg-primary ring-2 ring-background"
            ></i>{/if}
        </Button>
        <span class="h-4 w-px bg-border"></span><button
          aria-label="Personal settings"
          class="grid size-8 cursor-pointer place-items-center rounded-full border border-ocean-700 bg-linear-to-br from-ocean-800 to-ocean-950 text-[13px] font-semibold text-ocean-100 hover:border-ocean-500"
          onclick={() => ui.go('Settings')}
        >
          Z
        </button>
      </div>
    </header>
    <main class="relative min-h-0 flex-1 overflow-auto">
      {#if ui.isHttp && ui.loadError}
        <div class={cn(banner, 'border-amber-800 bg-warning-subtle text-amber-100')} role="alert">
          <span>{ui.loadError}</span>
          <Button variant="outline" class="ml-auto" disabled={ui.loading} onclick={() => ui.init()}>
            {ui.loading ? 'Retrying…' : 'Retry'}
          </Button>
        </div>
      {:else if ui.isHttp && ui.loading}
        <div class={cn(banner, 'border-border text-foreground')} role="status">
          Loading workspace from the local API…
        </div>
      {:else if ui.conflict && !ui.drawer}
        <div class={cn(banner, 'border-amber-800 bg-warning-subtle text-amber-100')} role="alert">
          <span>{ui.conflict}</span>
          <Button
            variant="ghost"
            size="icon-sm"
            class="ml-auto"
            aria-label="Dismiss conflict notice"
            onclick={() => ui.clearConflict()}
          >
            <X />
          </Button>
        </div>
      {/if}
      {#if home || ui.view === 'Conversation'}<Home {ui} />
      {:else if ui.view === 'Project' || ui.view === 'My issues'}<Board {ui} />
      {:else if ui.view === 'Artifacts'}<section class={page}>
          <Gallery {ui} />
        </section>
      {:else}{#key ui.view}<Directory {ui} />{/key}{/if}
    </main>
    {#if home}<footer
        class="pointer-events-none flex items-center justify-between px-4 py-1.5 text-xs text-muted-foreground sm:absolute sm:inset-x-0 sm:bottom-0 sm:px-8 sm:py-4 [&_button]:pointer-events-auto"
      >
        <Button
          variant="ghost"
          size="sm"
          class="text-muted-foreground"
          onclick={() => ui.go('Settings')}
        >
          <span class="size-1.75 rounded-full bg-ocean-400 shadow-[0_0_10px_var(--color-ocean-500)]"
          ></span>{ui.isHttp ? 'Local API · ' + ui.ready : 'Local prototype'}
        </Button><Button
          variant="ghost"
          size="sm"
          class="text-muted-foreground"
          onclick={() => {
            query = '';
            ui.drawer = 'Search';
          }}
          aria-label="Search workspace"
        >
          <Search class="size-3.5" />Search <Kbd><Command class="size-3" /> K</Kbd>
        </Button>
      </footer>{/if}
  </div>
</div>

{#snippet heading(title: string)}
  <div class="mb-5 flex items-center gap-2.5">
    <h2 class="text-[17px]">{title}</h2>
    <Button
      variant="ghost"
      size="icon"
      class="ml-auto"
      aria-label="Close panel"
      onclick={() => (ui.drawer = '')}
    >
      <X />
    </Button>
  </div>
{/snippet}

<!-- One modal root: Inbox and issue review slide in from the right, everything else is centred.
     Switching between them swaps the content in place, so only one dialog exists at a time. -->
<Dialog.Root open={side || centred} onOpenChange={dismiss}>
  {#if side}
    <Sheet.Content
      bind:ref={sheetPanel}
      side="right"
      showCloseButton={false}
      aria-label={ui.drawer}
      class={cn(
        'block w-full gap-0 overflow-y-auto bg-card p-4 sm:p-6',
        ui.drawer === 'Review' ? 'sm:max-w-190 has-[.wide]:sm:max-w-none' : 'sm:max-w-112',
      )}
    >
      {@render heading(ui.drawer === 'Review' ? ui.item : ui.drawer)}
      {#if ui.drawer === 'Inbox'}<Decisions {ui} />
      {:else}{#key ui.item}<Review {ui} />{/key}{/if}
    </Sheet.Content>
  {:else}
    <Dialog.Content
      bind:ref={dialogPanel}
      showCloseButton={false}
      aria-label={ui.drawer || 'Refresh required'}
      escapeKeydownBehavior={ui.stale ? 'ignore' : 'close'}
      interactOutsideBehavior={ui.stale ? 'ignore' : 'close'}
      class="block max-h-[92dvh] gap-0 overflow-y-auto bg-card p-4 sm:max-w-128 sm:p-6"
    >
      {#if ui.stale}<h2 class="text-lg">This workspace changed in another tab</h2>
        <p class="my-3 text-muted-foreground">Reload the latest version before continuing.</p>
        <Button onclick={() => location.reload()}>Reload workspace</Button>
      {:else if centred}
        {@render heading(ui.drawer)}
        {#if ui.drawer === 'Search'}
          <Input
            type="search"
            placeholder="Find an issue, project or page…"
            aria-label="Search workspace"
            bind:value={query}
          />
          <div class="mt-2 max-h-[55vh] overflow-auto">
            {#each ui.data.projects.filter((p) => p.name
                .toLowerCase()
                .includes(query.toLowerCase())) as p}
              <ListRow onclick={() => ui.go('Project', p.key)}>
                <Layers />{p.name}<small class="ml-auto">Project</small>
              </ListRow>
            {/each}
            {#each ui.data.issues.filter((i) => (i.key + ' ' + i.title + ' ' + i.artifact)
                .toLowerCase()
                .includes(query.toLowerCase())) as i}
              <ListRow onclick={() => ui.review(i.key)}>
                <small>{i.key}</small>{i.title}
              </ListRow>
            {/each}
            {#each [...groups.flatMap((g) => Object.keys(g.items)), 'Settings'].filter((n) => n
                .toLowerCase()
                .includes(query.toLowerCase())) as n}
              <ListRow onclick={() => ui.go(n)}><ChevronRight />{n}</ListRow>
            {/each}
          </div>
        {:else}{#key ui.drawer}<Editor {ui} />{/key}{/if}
      {/if}
    </Dialog.Content>
  {/if}
</Dialog.Root>
{#if ui.notice}<div
    class="fixed bottom-7 left-1/2 z-[60] -translate-x-1/2 rounded-xl border border-ocean-800 bg-neutral-800 px-5 py-3 text-[13px] text-foreground shadow-2xl animate-in fade-in-0 slide-in-from-bottom-2"
    role="status"
  >
    {ui.notice}
  </div>{/if}
