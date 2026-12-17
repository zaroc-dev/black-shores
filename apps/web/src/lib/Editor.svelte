<script lang="ts">
  import type { Workspace } from './workspace.svelte';
  import { priorities } from './fixtures';
  import { newIdempotencyKey } from './dataSource';
  import { untrack } from 'svelte';
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Input } from '#lib/components/ui/input/index.ts';
  import { Label } from '#lib/components/ui/label/index.ts';
  import { Textarea } from '#lib/components/ui/textarea/index.ts';
  import { NativeSelect, NativeSelectOption } from '#lib/components/ui/native-select/index.ts';
  import Notice from '#lib/components/Notice.svelte';

  const field = 'grid min-w-0 flex-1 gap-2 text-[13px] text-neutral-300';
  const hint = 'text-xs text-muted-foreground';

  let { ui }: { ui: Workspace } = $props();
  const kind = untrack(() => ui.drawer);
  const parent = untrack(() => (kind === 'New subissue' ? ui.item : ''));
  // Epic edits resolve their target by stable ID, never by title. This is the version the owner
  // saw: it changes only when a conflict shows them a newer one.
  let editing = $state(
    untrack(() =>
      kind === 'Edit epic' ? ui.current.epics.find((e) => e.id === ui.epicTarget) : undefined,
    ),
  );
  // New issues default to a project that accepts work, never an archived or missing one.
  const active = (key: string) => (ui.activeProjects.some((p) => p.key === key) ? key : '');
  let project = $state(
    untrack(() =>
      parent
        ? ui.projectFor(parent).key
        : (ui.view === 'Conversation' && active(ui.data.context)) ||
          active(ui.project) ||
          ui.activeProjects[0]?.key ||
          '',
    ),
  );
  let title = $state(
    untrack(() =>
      editing
        ? editing.title
        : ui.view === 'Conversation' && !parent && kind === 'New issue'
          ? ui.issueDraft.slice(0, 100)
          : '',
    ),
  );
  let key = $state(''),
    description = $state(untrack(() => editing?.description ?? '')),
    agent = $state(''),
    priority = $state('Medium'),
    epicId = $state(''),
    criteria = $state(''),
    error = $state('');
  // Identifies this open form, so its retries replay one intent and a new form starts another.
  const form = newIdempotencyKey();
  const label = kind === 'New project' ? 'Name' : 'Title';
  const epics = $derived(ui.projectFor(project).epics);
  const action = $derived(kind === 'Edit epic' ? 'Save epic' : 'Create ' + kind.slice(4));

  async function submit() {
    if (!title.trim() || ui.busy) return;
    error = '';
    if (kind === 'New project') {
      // Uppercasing is input convenience; the server validates the exact key it receives.
      key = key.trim().toUpperCase();
      if (!/^[A-Z][A-Z0-9]{0,9}$/.test(key)) {
        error = 'Use a key of 1–10 letters or digits, starting with a letter.';
        return;
      }
      const created = await ui.createProject(key, title.trim(), description, form);
      if (created) {
        ui.drawer = '';
        ui.go('Project', created.key);
      } else error = ui.conflict || 'The project was not created.';
    } else if (kind === 'New epic') {
      if (await ui.createEpic(ui.current.key, title.trim(), description, form)) ui.drawer = '';
      else error = ui.conflict || 'The epic was not created.';
    } else if (kind === 'Edit epic') {
      if (!editing) {
        error = 'This epic no longer exists.';
        return;
      }
      const id = editing.id;
      if (await ui.updateEpic(editing, title.trim(), description, form)) {
        ui.drawer = '';
        return;
      }
      error = ui.conflict || 'The epic was not saved.';
      // An unknown outcome keeps the original command for retry. A settled failure, such as a
      // conflict, shows the current epic; only the owner's next save applies over that version.
      if (ui.hasPendingIntent('epic.update', id)) return;
      const current = ui.current.epics.find((e) => e.id === id);
      if (!current) {
        editing = undefined;
        error = 'This epic no longer exists.';
      } else if (current.version !== editing.version) {
        editing = current;
        error += ` It is now titled “${current.title}”. Save again to replace it with your changes.`;
      }
    } else {
      if (!project) {
        error = 'Create or restore a project before adding issues.';
        return;
      }
      const created = await ui.create(
        project,
        title.trim(),
        agent,
        parent,
        priority,
        description,
        epicId,
        criteria,
        form,
      );
      if (created) {
        ui.review(created.key);
      } else if (ui.conflict) {
        error = ui.conflict;
      }
    }
  }
</script>

<form
  class="flex flex-col gap-4"
  onsubmit={(e) => {
    e.preventDefault();
    void submit();
  }}
>
  <Label class={field}>{label}<Input required disabled={ui.busy} bind:value={title} /></Label>
  {#if kind === 'New project'}
    <Label class={field}>
      Project key<Input
        placeholder="WEB"
        autocapitalize="characters"
        maxlength={10}
        disabled={ui.busy}
        bind:value={key}
      />
    </Label>
    <small class={hint}>The key prefixes issue identifiers and cannot be changed later.</small>
  {:else if kind !== 'New epic' && kind !== 'Edit epic'}
    <div class="flex flex-wrap gap-3">
      <Label class={field}>
        Project<NativeSelect
          class="w-full"
          disabled={!!parent || ui.busy}
          bind:value={project}
          onchange={() => (epicId = '')}
        >
          {#each ui.data.projects.filter((p) => !p.archivedAt || p.key === project) as p}<NativeSelectOption
              value={p.key}
            >
              {p.name}
            </NativeSelectOption>{/each}
        </NativeSelect>
      </Label>
      {#if !parent}<Label class={field}>
          Epic<NativeSelect class="w-full" disabled={ui.busy} bind:value={epicId}>
            <NativeSelectOption value="">
              None
            </NativeSelectOption>{#each epics as e (e.id)}<NativeSelectOption value={e.id}>
                {e.title}
              </NativeSelectOption>{/each}
          </NativeSelect>
        </Label>{/if}
    </div>
    {#if parent}<small class={hint}>
        Subissues belong to the same epic as {parent}.
      </small>{/if}
    <div class="flex flex-wrap gap-3">
      <Label class={field}>
        Assignee<NativeSelect class="w-full" disabled={ui.busy} bind:value={agent}>
          <NativeSelectOption value="">
            Unassigned
          </NativeSelectOption>{#each ui.data.agents.filter((a) => !a.disabled && !a.temporaryIssueId) as a}<NativeSelectOption>
              {a.name}
            </NativeSelectOption>{/each}
        </NativeSelect>
      </Label>
      <Label class={field}>
        Priority<NativeSelect class="w-full" disabled={ui.busy} bind:value={priority}>
          {#each priorities as p}<NativeSelectOption>{p}</NativeSelectOption>{/each}
        </NativeSelect>
      </Label>
    </div>
    {#if ui.isHttp && agent}
      <small class={hint}>
        Issue starts in Backlog. Authorize or assign {agent} in the issue view to start a run.
      </small>
    {/if}
    <Label class={field}>Acceptance criteria<Input disabled={ui.busy} bind:value={criteria} /></Label>
  {/if}
  <Label class={field}>
    Description<Textarea disabled={ui.busy} bind:value={description} />
  </Label>
  {#if error}<Notice tone="danger" role="alert">{error}</Notice>{/if}
  <!-- The name stays stable while a request is pending; aria-busy announces progress instead. -->
  <Button type="submit" size="lg" disabled={!title.trim() || ui.busy} aria-busy={ui.busy}>
    {action}
  </Button>
</form>
