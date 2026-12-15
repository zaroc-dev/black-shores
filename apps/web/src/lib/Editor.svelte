<script lang="ts">
  import type { Workspace } from './workspace.svelte';
  import { priorities } from './fixtures';
  import { untrack } from 'svelte';

  let { ui }: { ui: Workspace } = $props();
  const parent = untrack(() => (ui.drawer === 'New subissue' ? ui.item : ''));
  let project = $state(
    untrack(() =>
      parent
        ? ui.projectFor(parent).key
        : (ui.view === 'Conversation' && ui.data.context) ||
          ui.project ||
          ui.data.projects[0]?.key ||
          'WEB',
    ),
  );
  let title = $state(
    untrack(() => (ui.view === 'Conversation' && !parent ? ui.issueDraft.slice(0, 100) : '')),
  );
  let key = $state(''),
    description = $state(''),
    agent = $state(''),
    priority = $state('Medium'),
    epic = $state(''),
    criteria = $state(''),
    error = $state('');

  async function submit() {
    if (!title.trim() || ui.busy) return;
    error = '';
    if (ui.drawer === 'New project') {
      key = key.trim().toUpperCase();
      if (!/^[A-Z][A-Z0-9]{0,9}$/.test(key) || ui.data.projects.some((p) => p.key === key)) {
        error = 'Use a unique key of 1–10 letters or digits, starting with a letter.';
        return;
      }
      ui.data.projects.push({
        name: title.trim(),
        key,
        about: description,
        epics: [],
        pinned: true,
        delivery: 'Manual review',
        intake: false,
        mentions: false,
        version: 1,
      });
      ui.go('Project', key);
    } else if (ui.drawer === 'New epic') {
      if (ui.current.epics.includes(title.trim())) {
        error = 'Epic already exists.';
        return;
      }
      ui.current.epics.push(title.trim());
      ui.drawer = '';
    } else {
      const created = await ui.create(
        project,
        title.trim(),
        agent,
        parent,
        priority,
        description,
        epic,
        criteria,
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
  class="stack"
  onsubmit={(e) => {
    e.preventDefault();
    void submit();
  }}
>
  <label>Title<input required disabled={ui.busy} bind:value={title} /></label>
  {#if ui.drawer === 'New project'}<label>Project key<input placeholder="WEB" bind:value={key} /></label>
  {:else if ui.drawer !== 'New epic'}
    <div class="row">
      <label class="grow">
        Project<select disabled={!!parent || ui.busy} bind:value={project} onchange={() => (epic = '')}>
          {#each ui.data.projects as p}<option value={p.key}>{p.name}</option>{/each}
        </select>
      </label>
      {#if !parent && !ui.isHttp}<label class="grow">
          Epic<select disabled={ui.busy} bind:value={epic}>
            <option value="">None</option>{#each ui.projectFor(project).epics as e}<option>
                {e}
              </option>{/each}
          </select>
        </label>{/if}
    </div>
    <div class="row">
      <label class="grow">
        Assignee<select disabled={ui.busy} bind:value={agent}>
          <option value="">Unassigned</option>{#each ui.data.agents as a}<option>{a.name}</option>{/each}
        </select>
      </label>
      <label class="grow">
        Priority<select disabled={ui.busy} bind:value={priority}>
          {#each priorities as p}<option>{p}</option>{/each}
        </select>
      </label>
    </div>
    {#if ui.isHttp && agent}
      <small>
        Issue starts in Backlog. Authorize or assign {agent} in the issue view to start a run.
      </small>
    {/if}
    <label>Acceptance criteria<input disabled={ui.busy} bind:value={criteria} /></label>
  {/if}
  {#if ui.drawer !== 'New epic'}<label>
      Description<textarea disabled={ui.busy} bind:value={description}></textarea>
    </label>{/if}
  {#if error}<p role="alert">{error}</p>{/if}
  <button class="primary" disabled={!title.trim() || ui.busy}>Create {ui.drawer.slice(4)}</button>
</form>
