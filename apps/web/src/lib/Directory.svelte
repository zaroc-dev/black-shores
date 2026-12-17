<script lang="ts">
  import { changePassword, logout } from './auth';
  import Plus from '@lucide/svelte/icons/plus';
  import Pin from '@lucide/svelte/icons/pin';
  import PinOff from '@lucide/svelte/icons/pin-off';
  import ChevronRight from '@lucide/svelte/icons/chevron-right';
  import ArrowLeft from '@lucide/svelte/icons/arrow-left';
  import Play from '@lucide/svelte/icons/play';
  import Pause from '@lucide/svelte/icons/pause';
  import BookOpen from '@lucide/svelte/icons/book-open';
  import Layers from '@lucide/svelte/icons/layers';
  import Server from '@lucide/svelte/icons/server';
  import KeyRound from '@lucide/svelte/icons/key-round';
  import Box from '@lucide/svelte/icons/box';
  import Plug from '@lucide/svelte/icons/plug';
  import Zap from '@lucide/svelte/icons/zap';
  import Avatar from './Avatar.svelte';
  import { storageKey, type Workspace } from './workspace.svelte';
  import { revision, type AgentProfile, type ProfileDefinition } from './fixtures';
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Input } from '#lib/components/ui/input/index.ts';
  import { Label } from '#lib/components/ui/label/index.ts';
  import { Textarea } from '#lib/components/ui/textarea/index.ts';
  import { Badge } from '#lib/components/ui/badge/index.ts';
  import { Checkbox } from '#lib/components/ui/checkbox/index.ts';
  import * as Card from '#lib/components/ui/card/index.ts';
  import CoordinatorConnection from './CoordinatorConnection.svelte';
  import ForgeCredentials from './ForgeCredentials.svelte';
  import Knowledge from './Knowledge.svelte';
  import Learnings from './Learnings.svelte';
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
    selectedAgentId = $state(''),
    tab = $state('Activity'),
    search = $state(''),
    creating = $state(false),
    editingDefId = $state(''),
    confirm = $state(false);
  let name = $state(''),
    prompt = $state(''),
    project = $state('WEB'),
    trigger = $state('Manual'),
    role = $state(''),
    runtime = $state('codex'),
    model = $state('Codex'),
    env = $state('Web shell'),
    skillsCsv = $state(''),
    toolsCsv = $state(''),
    requestNames = $state<Record<string, string>>({}),
    promoteName = $state(''),
    exportedJson = $state(''),
    profileDraft = $state<{
      id: string;
      name: string;
      role: string;
      runtime: string;
      model: string;
      env: string;
      prompt: string;
      skillsCsv: string;
      toolsCsv: string;
    } | null>(null);
  const agent = $derived<AgentProfile | undefined>(
    ui.isHttp
      ? selectedAgentId
        ? data.agents.find((a) => a.id === selectedAgentId)
        : undefined
      : data.agents[index],
  );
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

  function parseCsv(raw: string): string[] {
    return raw
      .split(',')
      .map((s) => s.trim())
      .filter(Boolean);
  }

  function openDefinitionForm(def?: ProfileDefinition) {
    if (def) {
      editingDefId = def.id;
      name = def.name;
      role = def.role;
      runtime = def.runtime;
      model = def.model;
      env = def.environment;
      prompt = def.instructions;
      skillsCsv = (def.skillRefs ?? []).join(', ');
      toolsCsv = (def.toolRequests ?? []).join(', ');
    } else {
      editingDefId = '';
      name = '';
      role = '';
      runtime = 'codex';
      model = 'Codex';
      env = 'Web shell';
      prompt = '';
      skillsCsv = '';
      toolsCsv = '';
    }
    creating = true;
    index = -1;
    selectedAgentId = '';
  }

  function openAgent(a: AgentProfile, n: number) {
    index = n;
    selectedAgentId = a.id ?? '';
    tab = 'Activity';
    exportedJson = '';
    promoteName = a.name;
    profileDraft = {
      id: a.id ?? '',
      name: a.name,
      role: a.role,
      runtime: a.runtime ?? '',
      model: a.model,
      env: a.env,
      prompt: a.prompt,
      skillsCsv: (a.skillRefs ?? []).join(', '),
      toolsCsv: (a.toolRequests ?? []).join(', '),
    };
  }

  async function save() {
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
      if (ui.isHttp) {
        const payload = {
          name: name.trim(),
          role: role.trim(),
          instructions: prompt,
          runtime: runtime.trim() || 'codex',
          model: model.trim(),
          environment: env.trim(),
          skillRefs: parseCsv(skillsCsv),
          toolRequests: parseCsv(toolsCsv),
        };
        const existing = editingDefId
          ? (data.profileDefinitions ?? []).find((d) => d.id === editingDefId)
          : undefined;
        const ok = existing
          ? await ui.updateProfileDefinition(existing, payload)
          : await ui.createProfileDefinition(payload);
        if (!ok) return;
        creating = false;
        editingDefId = '';
        name = prompt = role = skillsCsv = toolsCsv = '';
        return;
      }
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
      {:else if view === 'Agents'}
        <Button
          size="lg"
          class="ml-auto"
          disabled={ui.busy || ui.unloaded}
          onclick={() => {
            if (creating) {
              creating = false;
              editingDefId = '';
            } else {
              openDefinitionForm();
            }
          }}
        >
          <Plus />Define profile
        </Button>
      {:else if !ui.isHttp && ['Knowledge', 'Automations'].includes(view)}
        <Button
          size="lg"
          class="ml-auto"
          onclick={() => {
            creating = !creating;
            index = -1;
          }}
        >
          <Plus />{view === 'Knowledge' ? 'New note' : 'New automation'}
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
          void save();
        }}
      >
        <Label class={field}>Name<Input required bind:value={name} /></Label>
        {#if view === 'Agents'}
          <Label class={field}>Role<Input required bind:value={role} /></Label>
          <div class="flex flex-wrap gap-3">
            {#if ui.isHttp}
              <Label class={field}>Runtime<Input bind:value={runtime} /></Label>
            {/if}
            <Label class={field}>
              Runtime / model<Input required={!ui.isHttp} bind:value={model} />
            </Label>
            <Label class={field}>Environment<Input required={!ui.isHttp} bind:value={env} /></Label>
          </div>
          {#if ui.isHttp}
            <div class="flex flex-wrap gap-3">
              <Label class={field}>
                Skills (comma-separated)<Input placeholder="review, git" bind:value={skillsCsv} />
              </Label>
              <Label class={field}>
                Tools (comma-separated)<Input placeholder="git, test" bind:value={toolsCsv} />
              </Label>
            </div>
            <small class={hint}>
              Saving a profile definition does not create an agent identity. Only the active coordinator
              creates identities from definitions; request creation after saving.
            </small>
          {:else}
            <small class={hint}>
              Only the active coordinator can create an identity. This request simulates delegation to
              Shorekeeper.
            </small>
            {#if !data.online}<p class={muted}>
                Shorekeeper is offline.
              </p>{:else if data.agents.some((a) => a.name === name)}<p class={muted}>
                Choose a distinct agent name.
              </p>{/if}
          {/if}
        {:else if !scoped}<Label class={field}>
            Project<NativeSelect class="w-full" bind:value={project}>
              {#each data.projects as p}<NativeSelectOption value={p.key}>
                  {p.name}
                </NativeSelectOption>{/each}
            </NativeSelect>
          </Label>{/if}
        <Label class={field}>
          {view === 'Knowledge'
            ? 'Markdown'
            : view === 'Agents' && ui.isHttp
              ? 'Instructions'
              : 'Prompt'}
          <Textarea required={!ui.isHttp || view !== 'Agents'} bind:value={prompt} />
        </Label>
        {#if view === 'Automations'}<Label class={field}>
            Trigger<NativeSelect class="w-full" bind:value={trigger}>
              <NativeSelectOption>Manual</NativeSelectOption><NativeSelectOption>
                Sunday · 18:00 Europe/Berlin
              </NativeSelectOption><NativeSelectOption>CI failure</NativeSelectOption>
            </NativeSelect>
          </Label>{/if}
        <div class="flex items-center gap-2.5">
          <Button
            variant="outline"
            onclick={() => {
              creating = false;
              editingDefId = '';
            }}
          >
            Cancel
          </Button><Button
            type="submit"
            class="ml-auto"
            disabled={ui.busy ||
              !name.trim() ||
              (!ui.isHttp && !prompt.trim()) ||
              (view === 'Agents' && !role.trim()) ||
              (view === 'Agents' &&
                !ui.isHttp &&
                (!data.online || data.agents.some((a) => a.name === name)))}
          >
            {view === 'Agents'
              ? ui.isHttp
                ? editingDefId
                  ? 'Save definition'
                  : 'Save profile definition'
                : 'Ask Shorekeeper to create'
              : 'Save'}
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
        {#each data.agents as a, n (a.id ?? a.name)}
          <button
            class="flex cursor-pointer flex-col gap-6 rounded-xl border bg-card p-5 text-left text-card-foreground transition-colors hover:border-ocean-700"
            onclick={() => openAgent(a, n)}
          >
            <span class="flex items-center gap-3">
              <Avatar name={a.name} size="lg" /><span class="grid gap-0.5">
                <span class="flex flex-wrap items-center gap-1.5">
                  <h2 class={h2}>{a.name}</h2>
                  {#if ui.isHttp && a.version}<Badge variant="outline">v{a.version}</Badge>{/if}
                  {#if a.temporaryIssueId}<Badge variant="warning">Temporary</Badge>{/if}
                  {#if a.disabled}<Badge variant="destructive">Disabled</Badge>{/if}
                  {#if a.origin === 'declarative'}<Badge variant="info">Declarative</Badge>{/if}
                </span>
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

      {#if ui.isHttp}
        {@const definitions = data.profileDefinitions ?? []}
        {@const requests = data.agentRequests ?? []}
        <section class="mt-8 flex flex-col gap-3" aria-label="Profile definitions">
          <div class="flex flex-wrap items-center gap-2">
            <h2 class={h2}>Profile definitions</h2>
            <small class={hint}>
              Only the active coordinator ({data.coordinatorName}) can turn a definition into a new agent
              identity.
            </small>
          </div>
          {#each definitions as def (def.id)}
            <Card.Root class="gap-3 px-5">
              <div class="flex flex-wrap items-center gap-2">
                <strong class="font-medium text-foreground">{def.name}</strong>
                <Badge variant="outline">v{def.version}</Badge>
                {#if def.origin === 'declarative'}
                  <Badge variant="info">Declarative · Read-only</Badge>
                {/if}
                <small class={hint}>
                  {def.role} · {def.runtime || 'default'} / {def.model || 'default'} · {def.environment ||
                    'local'}
                </small>
              </div>
              {#if def.instructions}
                <p class="text-sm text-muted-foreground">{def.instructions}</p>
              {/if}
              <div class="flex flex-wrap items-center gap-2">
                <Input
                  class="max-w-60"
                  placeholder={'Agent name (default: ' + def.name + ')'}
                  aria-label={'Requested agent name for ' + def.name}
                  value={requestNames[def.id] ?? ''}
                  oninput={(e) => {
                    requestNames = { ...requestNames, [def.id]: e.currentTarget.value };
                  }}
                />
                <Button
                  disabled={ui.busy}
                  onclick={async () => {
                    const req = await ui.requestAgentFromDefinition(def, requestNames[def.id]);
                    if (req) requestNames = { ...requestNames, [def.id]: '' };
                  }}
                >
                  Request agent
                </Button>
                {#if def.origin !== 'declarative'}
                  <Button variant="outline" disabled={ui.busy} onclick={() => openDefinitionForm(def)}>
                    Edit
                  </Button>
                {/if}
              </div>
            </Card.Root>
          {:else}
            <p class={muted}>
              No profile definitions yet. Click Define profile to author one; request creation from the
              coordinator when ready.
            </p>
          {/each}
        </section>

        {#if requests.length}
          <section class="mt-8 flex flex-col gap-2" aria-label="Agent creation requests">
            <h2 class={h2}>Creation requests</h2>
            {#each requests as req (req.id)}
              <ListRow>
                <span class="min-w-0 flex-1">
                  <strong class="font-medium">{req.requestedName}</strong>
                  <small class={hint}>
                    · from {req.definitionName} v{req.definitionVersion}
                    {#if req.error}
                      · {req.error}{/if}
                  </small>
                </span>
                <Badge
                  variant={req.state === 'fulfilled'
                    ? 'success'
                    : req.state === 'pending'
                      ? 'warning'
                      : 'destructive'}
                >
                  {req.state}
                </Badge>
              </ListRow>
            {/each}
          </section>
        {/if}
      {/if}
    {:else}
      <Button
        variant="link"
        class="px-0"
        onclick={() => {
          index = -1;
          selectedAgentId = '';
          exportedJson = '';
        }}
      >
        <ArrowLeft />All agents
      </Button>
      <div class="my-4.5 flex flex-wrap items-center gap-3">
        <Avatar name={agent.name} size="lg" />
        <div class="grid gap-0.5">
          <div class="flex flex-wrap items-center gap-2">
            <h2 class={h2}>{agent.name}</h2>
            {#if ui.isHttp && agent.version}<Badge variant="outline">v{agent.version}</Badge>{/if}
            {#if agent.temporaryIssueId}<Badge variant="warning">Temporary specialist</Badge>{/if}
            {#if agent.disabled}<Badge variant="destructive">Disabled</Badge>{/if}
            {#if agent.origin === 'declarative'}<Badge variant="info">
                Declarative · Read-only
              </Badge>{/if}
          </div>
          <small class={hint}>
            {agent.role} · {agent.model} · {agent.env}
            {#if agent.actorId}
              · actor {agent.actorId}{/if}
          </small>
        </div>
        {#if ui.isHttp && agent.id}
          <div class="ml-auto flex flex-wrap items-center gap-2">
            <Button
              variant="outline"
              disabled={ui.busy}
              onclick={async () => {
                const json = await ui.exportAgentProfile(agent);
                if (json) exportedJson = json;
              }}
            >
              Export JSON
            </Button>
            <Button
              variant="outline"
              disabled={ui.busy}
              onclick={() => void ui.toggleAgentProfile(agent, !agent.disabled)}
            >
              {agent.disabled ? 'Enable' : 'Disable'}
            </Button>
          </div>
        {/if}
      </div>
      {#if ui.isHttp && agent.temporaryIssueId}
        <Card.Root class="mb-4 gap-3 px-5">
          <div class="flex flex-wrap items-center gap-2">
            <strong class="text-sm font-medium">Promote temporary specialist</strong>
            <small class={hint}>
              Keep this identity, avatar and history as a permanent named profile available across
              issues.
            </small>
          </div>
          <div class="flex flex-wrap items-center gap-2">
            <Input class="max-w-70" aria-label="Promoted profile name" bind:value={promoteName} />
            <Button
              disabled={ui.busy || !promoteName.trim()}
              onclick={() => void ui.promoteAgentProfile(agent, promoteName)}
            >
              Promote to named profile
            </Button>
          </div>
        </Card.Root>
      {/if}
      {#if exportedJson}
        <Card.Root class="mb-4 gap-2 px-5">
          <div class="flex items-center justify-between">
            <h3 class={h3}>Exported profile definition</h3>
            <Button variant="ghost" size="sm" onclick={() => (exportedJson = '')}>Close</Button>
          </div>
          <pre class="overflow-x-auto rounded-lg bg-muted p-3 text-xs">{exportedJson}</pre>
        </Card.Root>
      {/if}
      <PageTabs
        items={['Activity', 'Experience', 'Learnings', 'Skills', 'Profile']}
        active={tab}
        onselect={(t) => {
          tab = t;
          if (t === 'Profile' && ui.isHttp && (!profileDraft || profileDraft.id !== agent.id)) {
            profileDraft = {
              id: agent.id ?? '',
              name: agent.name,
              role: agent.role,
              runtime: agent.runtime ?? '',
              model: agent.model,
              env: agent.env,
              prompt: agent.prompt,
              skillsCsv: (agent.skillRefs ?? []).join(', '),
              toolsCsv: (agent.toolRequests ?? []).join(', '),
            };
          }
        }}
      />
      {#if tab === 'Activity'}
        {#if ui.isHttp && (agent.activity?.length ?? 0) > 0}
          {#each agent.activity ?? [] as act (act.assignmentId)}
            <ListRow onclick={() => ui.review(act.issueKey)}>
              <small>{act.issueKey}</small>
              <span>{act.issueTitle}</span>
              <Badge variant="outline" class="ml-auto">v{act.profileVersion}</Badge>
              <small>{act.issueStatus}</small>
            </ListRow>
          {/each}
        {:else}
          {#each data.issues.filter((i) => i.agent === agent.name) as i}<ListRow
              onclick={() => ui.review(i.key)}
            >
              <small>{i.key}</small>{i.title}<small class="ml-auto">{i.state}</small>
            </ListRow>{:else}<p class={muted}>No assignments yet.</p>{/each}
        {/if}
      {:else if tab === 'Experience'}
        {#each data.issues.filter((i) => i.agent === agent.name && i.state === 'Done') as i}<ListRow
            onclick={() => ui.review(i.key)}
          >
            {i.key} · {i.revisions.at(-1)?.detail || i.description}
          </ListRow>{:else}<p class={muted}>No completed work yet.</p>{/each}
      {:else if tab === 'Learnings' && ui.isHttp && agent.actorId}
        <Learnings actorId={agent.actorId} name={agent.name} />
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
        {#if ui.isHttp && profileDraft}
          {@const readOnly = agent.origin === 'declarative'}
          <Card.Root class={panel}>
            {#if readOnly}
              <p class={muted}>
                Declarative profiles are read-only in the UI. Export JSON to review or edit in source.
              </p>
            {/if}
            <Label class={field}>
              Name<Input disabled={readOnly || ui.busy} bind:value={profileDraft.name} />
            </Label>
            <Label class={field}>
              Role<Input disabled={readOnly || ui.busy} bind:value={profileDraft.role} />
            </Label>
            <div class="flex flex-wrap gap-3">
              <Label class={field}>
                Runtime<Input disabled={readOnly || ui.busy} bind:value={profileDraft.runtime} />
              </Label>
              <Label class={field}>
                Model<Input disabled={readOnly || ui.busy} bind:value={profileDraft.model} />
              </Label>
              <Label class={field}>
                Environment<Input disabled={readOnly || ui.busy} bind:value={profileDraft.env} />
              </Label>
            </div>
            <div class="flex flex-wrap gap-3">
              <Label class={field}>
                Skills (comma-separated)<Input
                  disabled={readOnly || ui.busy}
                  bind:value={profileDraft.skillsCsv}
                />
              </Label>
              <Label class={field}>
                Tools (comma-separated)<Input
                  disabled={readOnly || ui.busy}
                  bind:value={profileDraft.toolsCsv}
                />
              </Label>
            </div>
            <Label class={field}>
              Instructions<Textarea disabled={readOnly || ui.busy} bind:value={profileDraft.prompt} />
            </Label>
            {#if !readOnly}
              <div class="flex items-center">
                <Button
                  class="ml-auto"
                  disabled={ui.busy || !profileDraft.role.trim()}
                  onclick={async () => {
                    if (!profileDraft) return;
                    const updated = await ui.updateAgentProfile(agent, {
                      name: profileDraft.name.trim(),
                      role: profileDraft.role.trim(),
                      runtime: profileDraft.runtime.trim(),
                      model: profileDraft.model.trim(),
                      environment: profileDraft.env.trim(),
                      instructions: profileDraft.prompt,
                      skillRefs: parseCsv(profileDraft.skillsCsv),
                      toolRequests: parseCsv(profileDraft.toolsCsv),
                    });
                    if (updated) {
                      profileDraft = {
                        id: updated.id ?? '',
                        name: updated.name,
                        role: updated.role,
                        runtime: updated.runtime ?? '',
                        model: updated.model,
                        env: updated.env,
                        prompt: updated.prompt,
                        skillsCsv: (updated.skillRefs ?? []).join(', '),
                        toolsCsv: (updated.toolRequests ?? []).join(', '),
                      };
                    }
                  }}
                >
                  Save new version
                </Button>
              </div>
            {/if}
          </Card.Root>
          {#if (agent.versions?.length ?? 0) > 0}
            <section class="mt-6 flex flex-col gap-2" aria-label="Profile version history">
              <h3 class={h3}>Immutable versions</h3>
              {#each agent.versions ?? [] as v (v.id)}
                <ListRow>
                  <Badge variant="outline">v{v.number}</Badge>
                  <span class="min-w-0 flex-1">
                    {v.role} · {v.model || v.runtime || 'default'}
                    <small class={hint}> · {v.digest.slice(0, 12)}</small>
                  </span>
                </ListRow>
              {/each}
            </section>
          {/if}
        {:else}
          <Card.Root class={panel}>
            <Label class={field}>Role<Input bind:value={agent.role} /></Label><Label class={field}>
              Runtime / model<Input bind:value={agent.model} />
            </Label><Label class={field}>Environment<Input bind:value={agent.env} /></Label><Label
              class={field}
            >
              Instructions<Textarea bind:value={agent.prompt} />
            </Label>
          </Card.Root>
        {/if}
      {:else}{@render skills()}{/if}
    {/if}
  {:else if view === 'Skills'}{@render skills()}
  {:else if view === 'Knowledge' && ui.isHttp}
    <Knowledge projectKey={scoped ? ui.project : undefined} />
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
    {#if ui.isHttp}
      <ForgeCredentials />
    {:else}
      <p class={muted}>Sample bindings only. No secret values are stored.</p>
      {#each data.bindings as b}<ListRow>
          <KeyRound class="text-muted-foreground" /><span class="grid min-w-0 gap-0.5">
            <strong class="font-medium">{b.name}</strong><small>{b.detail}</small>
          </span><Button variant="outline" class="ml-auto" onclick={() => (b.active = !b.active)}>
            {b.active ? 'Revoke' : 'Restore'}
          </Button>
        </ListRow>{:else}<p class={muted}>
          No external credentials enabled. Provider connections are disabled.
        </p>{/each}
    {/if}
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
  {:else if ui.isHttp && view === 'Integrations'}
    <CoordinatorConnection {ui} />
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
