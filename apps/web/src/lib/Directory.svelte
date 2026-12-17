<script lang="ts">
  import { changePassword, logout } from './auth';
  import {
    Plus,
    Pin,
    PinOff,
    ChevronRight,
    ArrowLeft,
    Play,
    Pause,
    BookOpen,
    Layers,
    Server,
    KeyRound,
    Box,
    Plug,
    Zap,
  } from '@lucide/svelte';
  import Avatar from './Avatar.svelte';
  import { storageKey, type Workspace } from './workspace.svelte';
  import { revision } from './fixtures';
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Input } from '#lib/components/ui/input/index.ts';
  import { Label } from '#lib/components/ui/label/index.ts';
  import { Textarea } from '#lib/components/ui/textarea/index.ts';
  import { Badge } from '#lib/components/ui/badge/index.ts';
  import { Checkbox } from '#lib/components/ui/checkbox/index.ts';
  import * as Card from '#lib/components/ui/card/index.ts';
  import { NativeSelect, NativeSelectOption } from '#lib/components/ui/native-select/index.ts';
  import ListRow from '#lib/components/ListRow.svelte';
  import PageTabs from '#lib/components/PageTabs.svelte';
  import { cn } from '#lib/utils.ts';
  import { page, pageTitle } from './styles.ts';

  const field = 'grid min-w-0 flex-1 gap-2 text-[13px] text-neutral-300';
  const hint = 'text-xs text-muted-foreground';
  const muted = 'my-2.5 leading-relaxed text-muted-foreground';
  const panel = 'mt-3 max-w-190 gap-4 px-5';
  const h2 = 'text-[19px]';
  const h3 = 'text-[15px]';
  const grid = 'grid grid-cols-[repeat(auto-fill,minmax(min(295px,100%),1fr))] gap-4.5';

  let { ui, scoped = false }: { ui: Workspace; scoped?: boolean } = $props();
  const view = $derived(scoped ? 'Knowledge' : ui.view);
  const data = $derived(ui.data);
  let index = $state(-1),
    tab = $state('Activity'),
    search = $state(''),
    creating = $state(false),
    confirm = $state(false);
  let name = $state(''),
    prompt = $state(''),
    project = $state('WEB'),
    trigger = $state('Manual'),
    role = $state(''),
    model = $state('Codex'),
    env = $state('Web shell');
  const agent = $derived(data.agents[index]);
  let currentPassword = $state(''),
    newPassword = $state(''),
    accountMessage = $state('');
  const infra = [
    {
      view: 'Workers',
      icon: Server,
      items: [
        [
          'Home server',
          'Online',
          'Ubuntu · 32 GB RAM · RX 6600',
          'Trusted sample work only. Local inference and media processing.',
        ],
        [
          'Desktop',
          'Asleep',
          'NixOS · Wake requires approval',
          'No automatic wake requests. Review the pending render in Inbox.',
        ],
      ],
    },
    {
      view: 'Environments',
      icon: Box,
      items: [
        [
          'Web shell',
          'Atlas',
          'flake.nix · devShells.default',
          'PostgreSQL and local preview services. Separate worktrees for parallel changes.',
        ],
        [
          'CAD shell',
          'Print lab',
          'flake.nix · devShells.cad',
          'Desktop only. Hardware access requires approval.',
        ],
        ['Local inference', 'Everyday', 'Ollama · local only', 'External inference is disabled.'],
      ],
    },
    {
      view: 'Integrations',
      icon: Plug,
      items: [
        [
          'Hermes',
          'Coordinator',
          'Shorekeeper · MCP and events',
          'Simulated coordinator. Manual issue assignment remains available offline.',
        ],
        [
          'GitHub',
          'Assignment intake',
          'Atlas · Agent account',
          'Intake and delivery preferences are under project settings.',
        ],
        [
          'GitLab',
          'Disconnected',
          'Issue intake disabled',
          'Requires a project mapping and an account binding.',
        ],
        [
          'Discord',
          'Thread relay',
          'Decisions and replies',
          'Private Home history stays in the workspace.',
        ],
        [
          'Runtimes',
          'Fixtures',
          'Codex · Claude · Antigravity · Ollama · Direct API',
          'No provider logins or API calls in this prototype.',
        ],
      ],
    },
  ];

  function save() {
    if (!name.trim()) return;
    const targetProject = scoped ? ui.project : project || data.projects[0]?.key || 'WEB';
    if (view === 'Knowledge') {
      data.notes.unshift({
        title: name,
        project: targetProject,
        text: '# ' + name + '\n\n' + prompt,
      });
      search = '';
    }
    if (view === 'Automations')
      data.routines.unshift({
        name,
        project: targetProject,
        trigger,
        prompt,
        history: [],
        paused: false,
      });
    if (view === 'Agents') {
      if (!data.online || data.agents.some((a) => a.name === name)) return;
      data.agents.unshift({ name, role, model, env, prompt, learning: '', active: false });
    }
    creating = false;
    index = 0;
    name = prompt = role = '';
  }

  async function invoke(r: (typeof data.routines)[number]) {
    const created = await ui.create(r.project, r.name, 'Echo', '', 'Medium', r.prompt);
    if (!created) return;
    created.state = 'In review';
    created.artifact = r.name + ' · Run ' + (r.history.length + 1);
    created.revisions = [revision('Echo', 'Sample run for “' + r.prompt + '”')];
    r.history.unshift(created.key);
    data.feed.unshift(created.key);
    ui.review(created.key);
  }
</script>

<section class={cn(!scoped && page)}>
  {#if !scoped}
    <div class="mb-6 flex flex-wrap items-center gap-2.5">
      <h1 class={pageTitle}>{view}</h1>
      {#if view === 'Projects'}<Button
          size="lg"
          class="ml-auto"
          disabled={ui.busy || ui.unloaded}
          onclick={() => (ui.drawer = 'New project')}
        >
          <Plus />New project
        </Button>
      {:else if !ui.isHttp && ['Knowledge', 'Agents', 'Automations'].includes(view)}
        <Button
          size="lg"
          class="ml-auto"
          onclick={() => {
            creating = !creating;
            index = -1;
          }}
        >
          <Plus />{view === 'Knowledge'
            ? 'New note'
            : view === 'Agents'
              ? 'Define profile'
              : 'New automation'}
        </Button>
      {/if}
    </div>
  {:else if !ui.isHttp}<Button
      variant="outline"
      onclick={() => {
        creating = !creating;
        index = -1;
      }}
    >
      <Plus />New note
    </Button>{/if}
  {#if creating}
    <Card.Root class={panel}>
      <form
        class="flex flex-col gap-4"
        onsubmit={(e) => {
          e.preventDefault();
          save();
        }}
      >
        <Label class={field}>Name<Input required bind:value={name} /></Label>
        {#if view === 'Agents'}
          <Label class={field}>Role<Input required bind:value={role} /></Label>
          <div class="flex flex-wrap gap-3">
            <Label class={field}>Runtime / model<Input required bind:value={model} /></Label><Label
              class={field}
            >
              Environment<Input required bind:value={env} />
            </Label>
          </div>
          <small class={hint}>
            Only the active coordinator can create an identity. This request simulates delegation to
            Shorekeeper.
          </small>
          {#if !data.online}<p class={muted}>
              Shorekeeper is offline.
            </p>{:else if data.agents.some((a) => a.name === name)}<p class={muted}>
              Choose a distinct agent name.
            </p>{/if}
        {:else if !scoped}<Label class={field}>
            Project<NativeSelect class="w-full" bind:value={project}>
              {#each data.projects as p}<NativeSelectOption value={p.key}>
                  {p.name}
                </NativeSelectOption>{/each}
            </NativeSelect>
          </Label>{/if}
        <Label class={field}>
          {view === 'Knowledge' ? 'Markdown' : 'Prompt'}<Textarea required bind:value={prompt} />
        </Label>
        {#if view === 'Automations'}<Label class={field}>
            Trigger<NativeSelect class="w-full" bind:value={trigger}>
              <NativeSelectOption>Manual</NativeSelectOption><NativeSelectOption>
                Sunday · 18:00 Europe/Berlin
              </NativeSelectOption><NativeSelectOption>CI failure</NativeSelectOption>
            </NativeSelect>
          </Label>{/if}
        <div class="flex items-center gap-2.5">
          <Button variant="outline" onclick={() => (creating = false)}>Cancel</Button><Button
            type="submit"
            class="ml-auto"
            disabled={!name.trim() ||
              !prompt.trim() ||
              (view === 'Agents' && (!data.online || data.agents.some((a) => a.name === name)))}
          >
            {view === 'Agents' ? 'Ask Shorekeeper to create' : 'Save'}
          </Button>
        </div>
      </form>
    </Card.Root>
  {:else if view === 'Projects'}
    {@const archivedProjects = data.projects.filter((p) => p.archivedAt)}
    {#if !ui.unloaded && !data.projects.some((p) => !p.archivedAt)}
      <p class={muted}>
        No projects yet. Create one to plan issues and epics; no agent or coordinator is needed.
      </p>
    {/if}
    <div class={grid}>
      {#each data.projects.filter((p) => !p.archivedAt) as p (p.key)}
        <Card.Root class="gap-3 px-5">
          <div class="flex items-center gap-2.5">
            <span class="grid size-9 flex-none place-items-center rounded-lg bg-info-subtle text-info">
              <Layers />
            </span>
            <h2 class={h2}>{p.name}</h2>
            {#if !ui.isHttp}
              <!-- Pins are demo-local preferences, not persisted server state. -->
              <Button
                variant="ghost"
                size="icon"
                class="ml-auto"
                aria-label={(p.pinned ? 'Unpin ' : 'Pin ') + p.name}
                onclick={() => (p.pinned = !p.pinned)}
              >
                {#if p.pinned}<Pin />{:else}<PinOff />{/if}
              </Button>
            {/if}
          </div>
          <p class="flex-1 leading-relaxed text-muted-foreground">{p.about || p.key}</p>
          <div class="flex items-center">
            <small class={hint}>
              {data.issues.filter((i) => i.key.startsWith(p.key + '-') && i.state !== 'Done').length} open
              issues
            </small><Button variant="link" class="ml-auto" onclick={() => ui.go('Project', p.key)}>
              Open board<ChevronRight />
            </Button>
          </div>
        </Card.Root>
      {/each}
    </div>
    {#if archivedProjects.length}
      <section class="mt-8 flex flex-col gap-2" aria-label="Archived projects">
        <h2 class={h2}>Archived</h2>
        {#each archivedProjects as p (p.key)}
          <ListRow>
            <Layers class="text-muted-foreground" /><span class="min-w-0 flex-1">
              {p.name}<small> · {p.key}</small>
            </span>
            <Button variant="link" onclick={() => ui.go('Project', p.key)}>View</Button>
            <Button
              variant="outline"
              aria-label={'Restore ' + p.name}
              disabled={ui.busy}
              onclick={() => void ui.restoreProject(p)}
            >
              Restore
            </Button>
          </ListRow>
        {/each}
      </section>
    {/if}
  {:else if view === 'Agents'}
    {#if !agent}
      <div class={grid}>
        {#each data.agents as a, n}
          <button
            class="flex cursor-pointer flex-col gap-6 rounded-xl border bg-card p-5 text-left text-card-foreground transition-colors hover:border-ocean-700"
            onclick={() => {
              index = n;
              tab = 'Activity';
            }}
          >
            <span class="flex items-center gap-3">
              <Avatar name={a.name} size="lg" /><span class="grid gap-0.5">
                <h2 class={h2}>{a.name}</h2>
                <small class={hint}>{a.role}</small>
              </span><ChevronRight class="ml-auto text-muted-foreground" />
            </span>
            <span class="flex items-center">
              <small class={hint}>{a.model}</small><small class={cn(hint, 'ml-auto')}>
                {data.issues.filter((i) => i.agent === a.name && i.state !== 'Done').length} open
              </small>
            </span>
          </button>
        {/each}
      </div>
    {:else}
      <Button variant="link" class="px-0" onclick={() => (index = -1)}><ArrowLeft />All agents</Button>
      <div class="my-4.5 flex items-center gap-3">
        <Avatar name={agent.name} size="lg" />
        <div class="grid gap-0.5">
          <h2 class={h2}>{agent.name}</h2>
          <small class={hint}>{agent.role} · {agent.model} · {agent.env}</small>
        </div>
      </div>
      <PageTabs
        items={['Activity', 'Experience', 'Learnings', 'Skills', 'Profile']}
        active={tab}
        onselect={(t) => (tab = t)}
      />
      {#if tab === 'Activity'}
        {#each data.issues.filter((i) => i.agent === agent.name) as i}<ListRow
            onclick={() => ui.review(i.key)}
          >
            <small>{i.key}</small>{i.title}<small class="ml-auto">{i.state}</small>
          </ListRow>{:else}<p class={muted}>No assignments yet.</p>{/each}
      {:else if tab === 'Experience'}
        {#each data.issues.filter((i) => i.agent === agent.name && i.state === 'Done') as i}<ListRow
            onclick={() => ui.review(i.key)}
          >
            {i.key} · {i.revisions.at(-1)?.detail || i.description}
          </ListRow>{:else}<p class={muted}>No completed work yet.</p>{/each}
      {:else if tab === 'Learnings'}
        <Card.Root class={panel}>
          <h3 class={h3}>Personal correction</h3>
          <small class={hint}>Visible to you and {agent.name} · Owner feedback</small>
          <Label class={field}>Guidance<Textarea bind:value={agent.learning} /></Label><Label
            class="font-normal"
          >
            <Checkbox bind:checked={agent.active} />Use on relevant future runs
          </Label>
        </Card.Root>
      {:else if tab === 'Profile'}
        <Card.Root class={panel}>
          <Label class={field}>Role<Input bind:value={agent.role} /></Label><Label class={field}>
            Runtime / model<Input bind:value={agent.model} />
          </Label><Label class={field}>Environment<Input bind:value={agent.env} /></Label><Label
            class={field}
          >
            Instructions<Textarea bind:value={agent.prompt} />
          </Label>
        </Card.Root>
      {:else}{@render skills()}{/if}
    {/if}
  {:else if view === 'Skills'}{@render skills()}
  {:else if view === 'Knowledge'}
    <div class="my-5">
      <Input
        type="search"
        class="max-w-80"
        placeholder="Search Markdown and tags…"
        aria-label="Search knowledge"
        bind:value={search}
      />
    </div>
    {#each data.notes as note, n}
      {#if (!scoped || ui.project === note.project) && (note.title + note.text)
          .toLowerCase()
          .includes(search.toLowerCase())}
        <ListRow aria-expanded={index === n} onclick={() => (index = index === n ? -1 : n)}>
          <BookOpen class="text-muted-foreground" />{note.title}<small class="ml-auto">
            {ui.projectFor(note.project).name}
          </small><ChevronRight class="text-muted-foreground" />
        </ListRow>
        {#if index === n}<Label class={cn(field, 'my-3.5')}>
            Markdown · Saved locally<Textarea rows={9} bind:value={note.text} />
          </Label>{/if}
      {/if}
    {:else}<p class={muted}>No knowledge notes yet.</p>{/each}
  {:else if view === 'Automations'}
    <p class={muted}>Triggers are examples. Run now creates a local sample report.</p>
    {#each data.routines as r, n}
      <ListRow aria-expanded={index === n} onclick={() => (index = index === n ? -1 : n)}>
        <Zap class="text-muted-foreground" /><span class="grid min-w-0 gap-0.5">
          <strong class="font-medium">{r.name}</strong><small>
            {r.trigger} · {ui.projectFor(r.project).name}
          </small>
        </span><Badge class="ml-auto" variant={r.paused ? 'warning' : 'success'}>
          {r.paused ? 'Paused' : 'Enabled'}
        </Badge><ChevronRight class="text-muted-foreground" />
      </ListRow>
      {#if index === n}
        <Card.Root class={panel}>
          <Label class={field}>Prompt<Textarea bind:value={r.prompt} /></Label><Label class={field}>
            Trigger<NativeSelect class="w-full" bind:value={r.trigger}>
              <NativeSelectOption>Manual</NativeSelectOption><NativeSelectOption>
                Sunday · 18:00 Europe/Berlin
              </NativeSelectOption><NativeSelectOption>CI failure</NativeSelectOption>
            </NativeSelect>
          </Label>
          <div class="flex items-center gap-2.5">
            <Button variant="outline" onclick={() => (r.paused = !r.paused)}>
              <Pause />{r.paused ? 'Resume' : 'Pause'}
            </Button><Button
              class="ml-auto"
              disabled={r.paused || !r.prompt.trim() || ui.isHttp}
              onclick={() => void invoke(r)}
            >
              <Play />Run now
            </Button>
          </div>
          <h3 class={h3}>Run history</h3>
          {#each r.history as key}<ListRow onclick={() => ui.review(key)}>
              {key} · {ui.findOptional(key)?.artifact || key}<ChevronRight class="ml-auto" />
            </ListRow>{:else}<small class={hint}>No runs yet.</small>{/each}
        </Card.Root>
      {/if}
    {:else}<p class={muted}>No automations configured yet.</p>{/each}
  {:else if view === 'Credentials'}
    {#if !ui.isHttp}<p class={muted}>Sample bindings only. No secret values are stored.</p>{/if}
    {#each data.bindings as b}<ListRow>
        <KeyRound class="text-muted-foreground" /><span class="grid min-w-0 gap-0.5">
          <strong class="font-medium">{b.name}</strong><small>{b.detail}</small>
        </span><Button variant="outline" class="ml-auto" onclick={() => (b.active = !b.active)}>
          {b.active ? 'Revoke' : 'Restore'}
        </Button>
      </ListRow>{:else}<p class={muted}>
        No external credentials enabled. Provider connections are disabled.
      </p>{/each}
  {:else if view === 'Settings'}
    <Card.Root class={panel}>
      <h2 class={h2}>Personal workspace</h2>
      <Label class="font-normal"><Checkbox bind:checked={data.showWaves} />Home wave artwork</Label>
      {#if !ui.isHttp}
        <Label class="font-normal">
          <Checkbox bind:checked={data.online} />Shorekeeper available
        </Label>
      {/if}
      <h3 class={h3}>{ui.isHttp ? 'Local API · ' + ui.ready : 'Local prototype · ' + ui.ready}</h3>
      {#if ui.isHttp}
        <p class={muted}>
          Connected to the Black Shores API backed by PostgreSQL. Agent runtimes and external
          integrations are not connected yet.
        </p>
        <h2 class={h2}>Account</h2>
        <form
          class="flex flex-col gap-4"
          onsubmit={async (e) => {
            e.preventDefault();
            accountMessage = '';
            try {
              await changePassword(currentPassword, newPassword);
              currentPassword = newPassword = '';
              accountMessage = 'Password changed. Other sessions were signed out.';
            } catch (err) {
              accountMessage = err instanceof Error ? err.message : 'Password change failed.';
            }
          }}
        >
          <Label class={field}>
            Current password<Input
              type="password"
              required
              autocomplete="current-password"
              bind:value={currentPassword}
            />
          </Label>
          <Label class={field}>
            New password<Input
              type="password"
              required
              minlength={12}
              autocomplete="new-password"
              bind:value={newPassword}
            />
          </Label>
          {#if accountMessage}<p class={muted} role="status">{accountMessage}</p>{/if}
          <div class="flex items-center gap-2.5">
            <Button variant="outline" type="submit">Change password</Button>
            <Button
              variant="destructive"
              onclick={async () => {
                try {
                  await logout();
                } finally {
                  location.reload();
                }
              }}
            >
              Sign out
            </Button>
          </div>
        </form>
      {:else}
        <p class={muted}>
          Sample agents, decisions and project data live in this browser. Only the development API
          readiness check uses the network. Nothing is sent to a provider.
        </p>
        {#if confirm}<p class={muted}>This clears your local edits, conversations and sample reviews.</p>
          <div class="flex items-center gap-2.5">
            <Button variant="outline" onclick={() => (confirm = false)}>Cancel</Button><Button
              variant="destructive"
              onclick={() => {
                localStorage.removeItem(storageKey);
                location.hash = '';
                location.reload();
              }}
            >
              Confirm reset
            </Button>
          </div>
        {:else}<Button variant="destructive" class="self-start" onclick={() => (confirm = true)}>
            Reset prototype
          </Button>{/if}
      {/if}
    </Card.Root>
  {:else if ui.isHttp}
    <p class="rounded-xl border bg-card p-5 text-muted-foreground">
      {view === 'Workers'
        ? 'No workers are registered. Running agents on your own machines is not available yet.'
        : view === 'Environments'
          ? 'No project environments are configured yet.'
          : 'No forge or messaging integrations are connected yet.'}
    </p>
  {:else}
    {#each infra.filter((s) => s.view === view) as group}
      <p class={muted}>Local simulation · No external connections</p>
      {#each group.items as item, n}
        <ListRow aria-expanded={n === index} onclick={() => (index = n === index ? -1 : n)}>
          <group.icon class="text-muted-foreground" /><span class="grid min-w-0 flex-1 gap-0.5">
            <strong class="font-medium">{item[0]}</strong><small>{item[2]}</small>
          </span><Badge variant="info">
            {item[1]}
          </Badge><ChevronRight class="text-muted-foreground" />
        </ListRow>
        {#if n === index}<div class="my-2 rounded-xl border bg-card p-5 text-muted-foreground">
            {item[3]}{#if item[0] === 'Desktop' && ui.pending.some((d) => d.key === 'LAB-4')}<Button
                variant="link"
                onclick={() => ui.inbox('LAB-4')}
              >
                Review request
              </Button>{/if}
          </div>{/if}
      {/each}
    {/each}
  {/if}
</section>
{#snippet skills()}
  {#each data.skills as s}
    <details class="my-3 rounded-xl border bg-card p-5">
      <summary class="text-foreground">
        {s.name} <small class={hint}>· {s.scope} · v{s.version} · {s.status}</small>
      </summary>
      <p class={muted}>{s.trigger}</p>
      <pre>{s.text}</pre>
      {#if s.status === 'Draft'}<Button class="mt-3" onclick={() => ui.inbox('skill')}>
          Review draft
        </Button>
      {:else if s.status !== 'Dismissed'}<Button
          variant="outline"
          class="mt-3"
          onclick={() => (s.status = s.status === 'Active' ? 'Disabled' : 'Active')}
        >
          {s.status === 'Active' ? 'Disable' : 'Enable'}
        </Button>{/if}
    </details>
  {:else}<p class={muted}>No skills configured yet.</p>{/each}
{/snippet}
