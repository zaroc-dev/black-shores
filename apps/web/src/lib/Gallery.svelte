<script lang="ts">
  import type { Workspace } from './workspace.svelte';
  import ArrowUpRight from '@lucide/svelte/icons/arrow-up-right';
  import Evidence from './Evidence.svelte';
  import { Badge } from '#lib/components/ui/badge/index.ts';
  import { Label } from '#lib/components/ui/label/index.ts';
  import { Checkbox } from '#lib/components/ui/checkbox/index.ts';
  import { NativeSelect, NativeSelectOption } from '#lib/components/ui/native-select/index.ts';
  import { pageTitle } from './styles.ts';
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
  const select = 'min-w-26 flex-[1_1_43%] sm:flex-1';
</script>

<div class="mx-auto max-w-176">
  {#if !project}<h1 class={pageTitle + ' mb-6'}>Artifacts</h1>{/if}
  <div class="my-5 flex flex-wrap items-center gap-2">
    {#if !project}<NativeSelect class={select} aria-label="Project" bind:value={filter}>
        <NativeSelectOption value="">
          All projects
        </NativeSelectOption>{#each ui.data.projects as p}<NativeSelectOption value={p.key}>
            {p.name}
          </NativeSelectOption>{/each}
      </NativeSelect>{/if}
    <NativeSelect class={select} aria-label="Producer" bind:value={agent}>
      <NativeSelectOption value="">
        All agents
      </NativeSelectOption>{#each producers as a}<NativeSelectOption>{a}</NativeSelectOption>{/each}
    </NativeSelect>
    <NativeSelect class={select} aria-label="Type" bind:value={type}>
      <NativeSelectOption value="">
        All types
      </NativeSelectOption>{#each ['App', 'Report', 'Note', 'Model'] as t}<NativeSelectOption>
          {t}
        </NativeSelectOption>{/each}
    </NativeSelect>
    <NativeSelect class={select} aria-label="Verdict" bind:value={status}>
      <NativeSelectOption value="">
        All states
      </NativeSelectOption>{#each ['Accepted', 'Pending', 'Changes requested', 'Rejected', 'Feedback'] as v}<NativeSelectOption>
          {v}
        </NativeSelectOption>{/each}
    </NativeSelect>
    <Label class="text-xs font-normal sm:ml-auto">
      <Checkbox bind:checked={history} />Show all revisions
    </Label>
  </div>
  <div class="flex flex-col gap-5 sm:gap-7.5">
    {#each results as { i, index, rev } (i.key + '-' + (rev.id ?? index))}
      <article
        class="min-w-0 motion-safe:animate-in motion-safe:fade-in-0 motion-safe:slide-in-from-bottom-2"
      >
        <button
          class="group/artifact block w-full cursor-pointer overflow-hidden rounded-2xl border bg-card text-left transition-colors hover:border-ocean-700 hover:bg-neutral-900/80"
          onclick={() => ui.review(i.key, index)}
          aria-label={i.artifact +
            ' · v' +
            (rev.number ?? index + 1) +
            ' · ' +
            rev.author +
            ' · ' +
            i.key}
        >
          <div class="flex items-center gap-3 p-3.5 sm:px-5 sm:py-4">
            <Avatar name={rev.author} size="lg" />
            <div class="min-w-0 flex-1">
              <b class="font-semibold">{rev.author}</b>
              <small class="mt-0.5 block text-xs text-muted-foreground">
                {ui.projectFor(i.key).name} · {i.key}
              </small>
            </div>
            <Badge
              variant={rev.verdict === 'Accepted'
                ? 'success'
                : rev.verdict === 'Pending'
                  ? 'violet'
                  : rev.verdict === 'Feedback'
                    ? 'info'
                    : 'warning'}
            >
              {rev.verdict}
            </Badge>
          </div>
          <Evidence issue={i} {index} snapshot />
          <div class="flex items-center gap-3 p-3.5 sm:px-5 sm:py-4">
            <div class="min-w-0 flex-1">
              <h2 class="text-[15px] [overflow-wrap:anywhere] sm:text-[17px]">{i.artifact}</h2>
              <small class="mt-0.5 block text-xs text-muted-foreground">
                {i.type} · v{rev.number ?? index + 1} of {i.revisions.length}
              </small>
            </div>
            <span class="inline-flex items-center gap-1 text-[13px] font-medium text-link">
              {(rev.verdict === 'Pending' || rev.verdict === 'Feedback') &&
              index === i.revisions.length - 1
                ? 'Review'
                : 'Open'}<ArrowUpRight
                class="transition-transform group-hover/artifact:translate-x-0.5 group-hover/artifact:-translate-y-0.5"
              />
            </span>
          </div>
        </button>
      </article>
    {:else}
      <p class="text-muted-foreground">No matching artifacts.</p>
    {/each}
  </div>
</div>
