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

<section class:page={!scoped}>
  {#if !scoped}
    <div class="row wrap">
      <h1>{view}</h1>
      {#if view === 'Projects'}<button
          class="primary push"
          disabled={ui.busy || ui.unloaded}
          onclick={() => (ui.drawer = 'New project')}
        >
          <Plus />New project
        </button>
      {:else if !ui.isHttp && ['Knowledge', 'Agents', 'Automations'].includes(view)}
        <button
          class="primary push"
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
        </button>
      {/if}
    </div>
  {:else if !ui.isHttp}<button
      class="secondary"
      onclick={() => {
        creating = !creating;
        index = -1;
      }}
    >
      <Plus />New note
    </button>{/if}
  {#if creating}
    <form
      class="panel stack"
      onsubmit={(e) => {
        e.preventDefault();
        save();
      }}
    >
      <label>Name<input required bind:value={name} /></label>
      {#if view === 'Agents'}
        <label>Role<input required bind:value={role} /></label>
        <div class="row">
          <label class="grow">Runtime / model<input required bind:value={model} /></label><label
            class="grow"
          >
            Environment<input required bind:value={env} />
          </label>
        </div>
        <small>
          Only the active coordinator can create an identity. This request simulates delegation to
          Shorekeeper.
        </small>
        {#if !data.online}<p>
            Shorekeeper is offline.
          </p>{:else if data.agents.some((a) => a.name === name)}<p>
            Choose a distinct agent name.
          </p>{/if}
      {:else if !scoped}<label>
          Project<select bind:value={project}>
            {#each data.projects as p}<option value={p.key}>{p.name}</option>{/each}
          </select>
        </label>{/if}
      <label>
        {view === 'Knowledge' ? 'Markdown' : 'Prompt'}<textarea required bind:value={prompt}></textarea>
      </label>
      {#if view === 'Automations'}<label>
          Trigger<select bind:value={trigger}>
            <option>Manual</option><option>Sunday · 18:00 Europe/Berlin</option><option>
              CI failure
            </option>
          </select>
        </label>{/if}
      <div class="row">
        <button type="button" class="secondary" onclick={() => (creating = false)}>Cancel</button><button
          class="primary push"
          disabled={!name.trim() ||
            !prompt.trim() ||
            (view === 'Agents' && (!data.online || data.agents.some((a) => a.name === name)))}
        >
          {view === 'Agents' ? 'Ask Shorekeeper to create' : 'Save'}
        </button>
      </div>
    </form>
  {:else if view === 'Projects'}
    {@const archivedProjects = data.projects.filter((p) => p.archivedAt)}
    {#if !ui.unloaded && !data.projects.some((p) => !p.archivedAt)}
      <p>No projects yet. Create one to plan issues and epics; no agent or coordinator is needed.</p>
    {/if}
    <div class="grid">
      {#each data.projects.filter((p) => !p.archivedAt) as p (p.key)}
        <div class="panel stack">
          <div class="row">
            <span class="mark blue"><Layers /></span>
            <h2>{p.name}</h2>
            {#if !ui.isHttp}
              <!-- Pins are demo-local preferences, not persisted server state. -->
              <button
                class="icon push"
                aria-label={(p.pinned ? 'Unpin ' : 'Pin ') + p.name}
                onclick={() => (p.pinned = !p.pinned)}
              >
                {#if p.pinned}<Pin />{:else}<PinOff />{/if}
              </button>
            {/if}
          </div>
          <p class="grow">{p.about || p.key}</p>
          <div class="row">
            <small>
              {data.issues.filter((i) => i.key.startsWith(p.key + '-') && i.state !== 'Done').length} open
              issues
            </small><button class="link push" onclick={() => ui.go('Project', p.key)}>
              Open board<ChevronRight />
            </button>
          </div>
        </div>
      {/each}
    </div>
    {#if archivedProjects.length}
      <section class="stack" aria-label="Archived projects">
        <h2>Archived</h2>
        {#each archivedProjects as p (p.key)}
          <div class="line">
            <Layers /><span class="grow">{p.name}<small> · {p.key}</small></span>
            <button class="link" onclick={() => ui.go('Project', p.key)}>View</button>
            <button
              class="secondary"
              aria-label={'Restore ' + p.name}
              disabled={ui.busy}
              onclick={() => void ui.restoreProject(p)}
            >
              Restore
            </button>
          </div>
        {/each}
      </section>
    {/if}
  {:else if view === 'Agents'}
    {#if !agent}
      <div class="grid">
        {#each data.agents as a, n}
          <button
            class="panel stack agent"
            onclick={() => {
              index = n;
              tab = 'Activity';
            }}
          >
            <div class="row">
              <Avatar name={a.name} /><span>
                <h2>{a.name}</h2>
                <small>{a.role}</small>
              </span><ChevronRight class="push" />
            </div>
            <div class="row">
              <small>{a.model}</small><small class="push">
                {data.issues.filter((i) => i.agent === a.name && i.state !== 'Done').length} open
              </small>
            </div>
          </button>
        {/each}
      </div>
    {:else}
      <button class="link" onclick={() => (index = -1)}><ArrowLeft />All agents</button>
      <div class="row profile">
        <Avatar name={agent.name} />
        <div>
          <h2>{agent.name}</h2>
          <small>{agent.role} · {agent.model} · {agent.env}</small>
        </div>
      </div>
      <div class="tabs">
        {#each ['Activity', 'Experience', 'Learnings', 'Skills', 'Profile'] as t}<button
            class:active={tab === t}
            onclick={() => (tab = t)}
          >
            {t}
          </button>{/each}
      </div>
      {#if tab === 'Activity'}
        {#each data.issues.filter((i) => i.agent === agent.name) as i}<button
            class="line"
            onclick={() => ui.review(i.key)}
          >
            <small>{i.key}</small>{i.title}<small class="push">{i.state}</small>
          </button>{:else}<p>No assignments yet.</p>{/each}
      {:else if tab === 'Experience'}
        {#each data.issues.filter((i) => i.agent === agent.name && i.state === 'Done') as i}<button
            class="line"
            onclick={() => ui.review(i.key)}
          >
            {i.key} · {i.revisions.at(-1)?.detail || i.description}
          </button>{:else}<p>No completed work yet.</p>{/each}
      {:else if tab === 'Learnings'}
        <div class="panel stack">
          <h3>Personal correction</h3>
          <small>Visible to you and {agent.name} · Owner feedback</small>
          <label>Guidance<textarea bind:value={agent.learning}></textarea></label><label class="row">
            <input type="checkbox" bind:checked={agent.active} />Use on relevant future runs
          </label>
        </div>
      {:else if tab === 'Profile'}
        <div class="stack panel">
          <label>Role<input bind:value={agent.role} /></label><label>
            Runtime / model<input bind:value={agent.model} />
          </label><label>Environment<input bind:value={agent.env} /></label><label>
            Instructions<textarea bind:value={agent.prompt}></textarea>
          </label>
        </div>
      {:else}{@render skills()}{/if}
    {/if}
  {:else if view === 'Skills'}{@render skills()}
  {:else if view === 'Knowledge'}
    <div class="toolbar">
      <input type="search" placeholder="Search Markdown and tags…" bind:value={search} />
    </div>
    {#each data.notes as note, n}
      {#if (!scoped || ui.project === note.project) && (note.title + note.text)
          .toLowerCase()
          .includes(search.toLowerCase())}
        <button class="line" aria-expanded={index === n} onclick={() => (index = index === n ? -1 : n)}>
          <BookOpen />{note.title}<small class="push">
            {ui.projectFor(note.project).name}
          </small><ChevronRight />
        </button>
        {#if index === n}<label class="note">
            Markdown · Saved locally<textarea rows="9" bind:value={note.text}></textarea>
          </label>{/if}
      {/if}
    {:else}<p>No knowledge notes yet.</p>{/each}
  {:else if view === 'Automations'}
    <p>Triggers are examples. Run now creates a local sample report.</p>
    {#each data.routines as r, n}
      <button class="line" aria-expanded={index === n} onclick={() => (index = index === n ? -1 : n)}>
        <Zap /><span>
          <strong>{r.name}</strong><small>{r.trigger} · {ui.projectFor(r.project).name}</small>
        </span><span class={'chip push ' + (r.paused ? 'gold' : 'green')}>
          {r.paused ? 'Paused' : 'Enabled'}
        </span><ChevronRight />
      </button>
      {#if index === n}
        <div class="panel stack">
          <label>Prompt<textarea bind:value={r.prompt}></textarea></label><label>
            Trigger<select bind:value={r.trigger}>
              <option>Manual</option><option>Sunday · 18:00 Europe/Berlin</option><option>
                CI failure
              </option>
            </select>
          </label>
          <div class="row">
            <button class="secondary" onclick={() => (r.paused = !r.paused)}>
              <Pause />{r.paused ? 'Resume' : 'Pause'}
            </button><button
              class="primary push"
              disabled={r.paused || !r.prompt.trim() || ui.isHttp}
              onclick={() => void invoke(r)}
            >
              <Play />Run now
            </button>
          </div>
          <h3>Run history</h3>
          {#each r.history as key}<button class="line" onclick={() => ui.review(key)}>
              {key} · {ui.findOptional(key)?.artifact || key}<ChevronRight />
            </button>{:else}<small>No runs yet.</small>{/each}
        </div>
      {/if}
    {:else}<p>No automations configured yet.</p>{/each}
  {:else if view === 'Credentials'}
    {#if !ui.isHttp}<p>Sample bindings only. No secret values are stored.</p>{/if}
    {#each data.bindings as b}<div class="line">
        <KeyRound /><span><strong>{b.name}</strong><small>{b.detail}</small></span><button
          class="secondary push"
          onclick={() => (b.active = !b.active)}
        >
          {b.active ? 'Revoke' : 'Restore'}
        </button>
      </div>{:else}<p>No external credentials enabled. Provider connections are disabled.</p>{/each}
  {:else if view === 'Settings'}
    <div class="panel stack">
      <h2>Personal workspace</h2>
      <label class="row"><input type="checkbox" bind:checked={data.showWaves} />Home wave artwork</label>
      {#if !ui.isHttp}
        <label class="row">
          <input type="checkbox" bind:checked={data.online} />Shorekeeper available
        </label>
      {/if}
      <h3>{ui.isHttp ? 'Local API · ' + ui.ready : 'Local prototype · ' + ui.ready}</h3>
      {#if ui.isHttp}
        <p>
          Connected to the Black Shores API backed by PostgreSQL. Agent runtimes and external
          integrations are not connected yet.
        </p>
        <h2>Account</h2>
        <form
          class="stack"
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
          <label>
            Current password<input
              type="password"
              required
              autocomplete="current-password"
              bind:value={currentPassword}
            />
          </label>
          <label>
            New password<input
              type="password"
              required
              minlength="12"
              autocomplete="new-password"
              bind:value={newPassword}
            />
          </label>
          {#if accountMessage}<p role="status">{accountMessage}</p>{/if}
          <div class="row">
            <button class="secondary" type="submit">Change password</button>
            <button
              class="danger"
              type="button"
              onclick={async () => {
                try {
                  await logout();
                } finally {
                  location.reload();
                }
              }}
            >
              Sign out
            </button>
          </div>
        </form>
      {:else}
        <p>
          Sample agents, decisions and project data live in this browser. Only the development API
          readiness check uses the network. Nothing is sent to a provider.
        </p>
        {#if confirm}<p>This clears your local edits, conversations and sample reviews.</p>
          <div class="row">
            <button class="secondary" onclick={() => (confirm = false)}>Cancel</button><button
              class="danger"
              onclick={() => {
                localStorage.removeItem(storageKey);
                location.hash = '';
                location.reload();
              }}
            >
              Confirm reset
            </button>
          </div>
        {:else}<button class="danger" onclick={() => (confirm = true)}>Reset prototype</button>{/if}
      {/if}
    </div>
  {:else if ui.isHttp}
    <p class="panel">
      {view === 'Workers'
        ? 'No workers are registered. Running agents on your own machines is not available yet.'
        : view === 'Environments'
          ? 'No project environments are configured yet.'
          : 'No forge or messaging integrations are connected yet.'}
    </p>
  {:else}
    {#each infra.filter((s) => s.view === view) as group}
      <p>Local simulation · No external connections</p>
      {#each group.items as item, n}
        <button class="line" aria-expanded={n === index} onclick={() => (index = n === index ? -1 : n)}>
          <group.icon /><span class="grow"><strong>{item[0]}</strong><small>{item[2]}</small></span><span
            class="chip blue"
          >
            {item[1]}
          </span><ChevronRight />
        </button>
        {#if n === index}<div class="panel">
            {item[3]}{#if item[0] === 'Desktop' && ui.pending.some((d) => d.key === 'LAB-4')}<button
                class="link"
                onclick={() => ui.inbox('LAB-4')}
              >
                Review request
              </button>{/if}
          </div>{/if}
      {/each}
    {/each}
  {/if}
</section>
{#snippet skills()}
  {#each data.skills as s}
    <details class="panel">
      <summary>{s.name} <small>· {s.scope} · v{s.version} · {s.status}</small></summary>
      <p>{s.trigger}</p>
      <pre>{s.text}</pre>
      {#if s.status === 'Draft'}<button class="primary" onclick={() => ui.inbox('skill')}>
          Review draft
        </button>
      {:else if s.status !== 'Dismissed'}<button
          class="secondary"
          onclick={() => (s.status = s.status === 'Active' ? 'Disabled' : 'Active')}
        >
          {s.status === 'Active' ? 'Disable' : 'Enable'}
        </button>{/if}
    </details>
  {:else}<p>No skills configured yet.</p>{/each}
{/snippet}

<style>
  .agent {
    display: flex;
    align-items: stretch;
    text-align: left;
    gap: 24px;
  }
  .agent:hover {
    border-color: #466581;
  }
  .agent :global(.avatar),
  .profile :global(.avatar) {
    width: 46px;
    height: 46px;
    font-size: 20px;
  }
  .profile {
    margin: 18px 0;
  }
  .note {
    margin: 14px 0;
  }
  details {
    margin: 12px 0;
  }
  summary {
    cursor: pointer;
  }
  form,
  .panel.stack {
    max-width: 760px;
    margin-top: 12px;
  }
</style>
