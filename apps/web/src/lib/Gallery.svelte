<script lang="ts">
  import type { Workspace } from './workspace.svelte';
  import { ArrowUpRight } from '@lucide/svelte';
  import Evidence from './Evidence.svelte';
  import Avatar from './Avatar.svelte';

  let { ui, project = '' }: { ui: Workspace; project?: string } = $props();
  let filter = $state(''),
    agent = $state(''),
    type = $state(''),
    status = $state(''),
    history = $state(false);

  const producers = $derived([
    ...new Set([
      ...ui.data.agents.map((a) => a.name),
      ...ui.outputs.flatMap((i) => i.revisions.map((r) => r.author)).filter(Boolean),
    ]),
  ]);

  const results = $derived(
    ui.outputs
      .filter((i) => !(project || filter) || i.key.startsWith((project || filter) + '-'))
      .flatMap((i) =>
        i.revisions
          .map((rev, index) => ({ i, rev, index }))
          .reverse()
          .filter(
            ({ rev, index }) =>
              (history || index === i.revisions.length - 1) &&
              (!agent || agent === rev.author) &&
              (!type || type === i.type) &&
              (!status || status === rev.verdict),
          ),
      ),
  );
</script>

<div class="stream">
  {#if !project}<h1>Artifacts</h1>{/if}
  <div class="toolbar">
    {#if !project}<select aria-label="Project" bind:value={filter}>
        <option value="">All projects</option>{#each ui.data.projects as p}<option value={p.key}>
            {p.name}
          </option>{/each}
      </select>{/if}
    <select aria-label="Producer" bind:value={agent}>
      <option value="">All agents</option>{#each producers as a}<option>{a}</option>{/each}
    </select>
    <select aria-label="Type" bind:value={type}>
      <option value="">All types</option>{#each ['App', 'Report', 'Note', 'Model'] as t}<option>
          {t}
        </option>{/each}
    </select>
    <select aria-label="Verdict" bind:value={status}>
      <option value="">
        All states
      </option>{#each ['Accepted', 'Pending', 'Changes requested', 'Rejected', 'Feedback'] as v}<option>
          {v}
        </option>{/each}
    </select>
    <label class="row push"><input type="checkbox" bind:checked={history} />Show all revisions</label>
  </div>
  <div class="feed">
    {#each results as { i, index, rev } (i.key + '-' + (rev.id ?? index))}
      <article>
        <button
          onclick={() => ui.review(i.key, index)}
          aria-label={i.artifact +
            ' · v' +
            (rev.number ?? index + 1) +
            ' · ' +
            rev.author +
            ' · ' +
            i.key}
        >
          <div class="byline row">
            <Avatar name={rev.author} />
            <div class="grow">
              <b>{rev.author}</b>
              <small>{ui.projectFor(i.key).name} · {i.key}</small>
            </div>
            <span
              class={'chip ' +
                (rev.verdict === 'Accepted'
                  ? 'green'
                  : rev.verdict === 'Pending'
                    ? 'violet'
                    : rev.verdict === 'Feedback'
                      ? 'blue'
                      : 'gold')}
            >
              {rev.verdict}
            </span>
          </div>
          <Evidence issue={i} {index} snapshot />
          <div class="row caption">
            <div class="grow">
              <h2>{i.artifact}</h2>
              <small>{i.type} · v{rev.number ?? index + 1} of {i.revisions.length}</small>
            </div>
            <span class="open">
              {(rev.verdict === 'Pending' || rev.verdict === 'Feedback') &&
              index === i.revisions.length - 1
                ? 'Review'
                : 'Open'}<ArrowUpRight />
            </span>
          </div>
        </button>
      </article>
    {:else}
      <p>No matching artifacts.</p>
    {/each}
  </div>
</div>

<style>
  .stream {
    max-width: 704px;
    margin: 0 auto;
  }
  .toolbar {
    gap: 8px;
  }
  .toolbar select {
    flex: 1;
    min-width: 105px;
    max-width: 100%;
  }
  .toolbar label {
    font-size: 12px;
    gap: 4px;
  }
  .feed {
    display: flex;
    flex-direction: column;
    gap: 30px;
  }
  article {
    min-width: 0;
  }
  article button {
    display: block;
    width: 100%;
    text-align: left;
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: 17px;
    overflow: hidden;
  }
  article button:hover {
    border-color: #526c88;
    background: #121b26;
  }
  .byline,
  .caption {
    padding: 16px 20px;
    gap: 12px;
  }
  .byline :global(.avatar) {
    width: 34px;
    height: 34px;
    font-size: 15px;
  }
  small {
    display: block;
    margin-top: 3px;
  }
  .open {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: 13px;
    font-weight: 500;
    color: var(--blue);
  }
  .caption h2 {
    font-size: 17px;
    overflow-wrap: anywhere;
  }
  @media (max-width: 580px) {
    .toolbar select {
      flex: 1 1 43%;
    }
    .byline,
    .caption {
      padding: 13px;
    }
    .toolbar label {
      margin-left: 0;
    }
    .caption h2 {
      font-size: 15px;
    }
    .feed {
      gap: 20px;
    }
  }
  @media (prefers-reduced-motion: no-preference) {
    .open :global(svg) {
      transition: translate 0.18s;
    }
    button:hover .open :global(svg) {
      translate: 2px -2px;
    }
    article {
      animation: appear 0.24s ease-out;
    }
    @keyframes appear {
      from {
        opacity: 0;
        translate: 0 10px;
      }
    }
  }
</style>
