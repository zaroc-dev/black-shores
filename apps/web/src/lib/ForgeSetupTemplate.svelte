<script lang="ts">
  import {
    getForgeSetupTemplate,
    type ForgeProvider,
    type SetupMode,
    type SetupTemplate,
  } from './forge';
  import { Badge } from '#lib/components/ui/badge/index.ts';
  import * as Card from '#lib/components/ui/card/index.ts';
  import { Label } from '#lib/components/ui/label/index.ts';
  import { NativeSelect, NativeSelectOption } from '#lib/components/ui/native-select/index.ts';
  import Notice from '#lib/components/Notice.svelte';

  let {
    provider = $bindable<ForgeProvider>('github'),
    mode = $bindable<SetupMode>('gh_cli'),
    projectKey = '',
    allowSelection = true,
  }: {
    provider?: ForgeProvider;
    mode?: SetupMode;
    projectKey?: string;
    allowSelection?: boolean;
  } = $props();

  const field = 'grid min-w-0 flex-1 gap-1.5 text-[13px] text-neutral-300';
  const hint = 'text-xs text-muted-foreground';
  const code =
    'block overflow-x-auto rounded-md bg-neutral-950/60 px-3 py-2 font-mono text-xs whitespace-pre text-foreground';

  let template = $state<SetupTemplate | null>(null);
  let loading = $state(false);
  let loadError = $state('');

  const modesByProvider: Record<ForgeProvider, { value: SetupMode; label: string }[]> = {
    github: [
      { value: 'gh_cli', label: 'Isolated gh CLI' },
      { value: 'github_app', label: 'GitHub App + Webhook' },
    ],
    gitlab: [
      { value: 'glab_cli', label: 'Isolated glab CLI' },
      { value: 'gitlab_token', label: 'GitLab Project/Group Token + Webhook' },
    ],
  };

  $effect(() => {
    const valid = modesByProvider[provider].map((m) => m.value);
    if (!valid.includes(mode)) {
      mode = valid[0];
      return;
    }
    const p = provider;
    const m = mode;
    const pk = projectKey || undefined;
    let cancelled = false;
    loading = true;
    loadError = '';
    getForgeSetupTemplate(p, m, pk)
      .then((res) => {
        if (!cancelled) template = res.template;
      })
      .catch((err) => {
        if (!cancelled) {
          template = null;
          loadError = err instanceof Error ? err.message : 'Unable to load setup template.';
        }
      })
      .finally(() => {
        if (!cancelled) loading = false;
      });
    return () => {
      cancelled = true;
    };
  });
</script>

<Card.Root
  class="mt-4 max-w-220 gap-4 px-5"
  role="region"
  aria-label="Forge setup template and checklist"
>
  <div class="flex flex-wrap items-center gap-2">
    <h2 class="text-[19px]">Setup template and owner checklist</h2>
    {#if template}
      <Badge variant={template.externalSetupBlocked ? 'warning' : 'success'}>
        {template.externalSetupBlocked ? 'External setup blocked' : 'Verified'}
      </Badge>
    {/if}
  </div>

  {#if allowSelection}
    <div class="flex flex-wrap gap-3">
      <Label class={field}>
        Template provider
        <NativeSelect class="w-full" aria-label="Template provider" bind:value={provider}>
          <NativeSelectOption value="github">GitHub</NativeSelectOption>
          <NativeSelectOption value="gitlab">GitLab</NativeSelectOption>
        </NativeSelect>
      </Label>
      <Label class={field}>
        Template integration mode
        <NativeSelect class="w-full" aria-label="Template integration mode" bind:value={mode}>
          {#each modesByProvider[provider] as opt (opt.value)}
            <NativeSelectOption value={opt.value}>{opt.label}</NativeSelectOption>
          {/each}
        </NativeSelect>
      </Label>
    </div>
  {/if}

  {#if loading && !template}
    <p class={hint}>Loading setup template…</p>
  {:else if loadError}
    <Notice tone="neutral" role="note">{loadError}</Notice>
  {:else if template}
    <p class="text-sm leading-relaxed text-muted-foreground">{template.summary}</p>
    {#if template.externalSetupBlocked}
      <Notice tone="warning" role="note">
        Real forge setup remains blocked ({template.blockedReason || 'external_setup_required'}) until
        required owner steps and broker verification complete. No IDs, hosts, or tokens are invented.
      </Notice>
    {/if}
    <p class={hint}>{template.accountRecommendation}</p>
    <p class={hint}>{template.gitTransportNote}</p>

    <div class="grid gap-2">
      <h3 class="text-[15px]">Minimum required permissions</h3>
      <ul class="grid gap-1.5 text-sm">
        {#each template.requiredPermissions as perm}
          <li class="rounded-lg border px-3 py-2">
            <strong class="font-medium">{perm.scope}</strong>
            <span class="text-xs text-muted-foreground"> · {perm.access}</span>
            <p class={hint}>{perm.purpose}</p>
          </li>
        {/each}
      </ul>
    </div>

    <div class="grid gap-2">
      <h3 class="text-[15px]">Callback and webhook verification</h3>
      <div class="rounded-lg border px-3 py-2 text-sm">
        <p>
          Endpoint template: <code>{template.callbackVerification.endpointTemplate}</code>
        </p>
        <p class={hint}>
          Header: <code>{template.callbackVerification.signatureHeader}</code> ({template
            .callbackVerification.algorithm}) · Delivery ID:
          <code>{template.callbackVerification.deliveryIdHeader}</code>
          · Secret ref: <code>{template.callbackVerification.secretRefPlaceholder}</code>
        </p>
        <ul class="mt-2 list-disc space-y-1 pl-5 text-xs text-muted-foreground">
          {#each template.callbackVerification.steps as step}
            <li>{step}</li>
          {/each}
        </ul>
      </div>
    </div>

    <div class="grid gap-2">
      <h3 class="text-[15px]">Secret references (never raw secrets)</h3>
      <div class="grid gap-1.5 text-sm">
        {#each template.secretReferences as sr}
          <div class="rounded-lg border px-3 py-2">
            <div class="flex flex-wrap items-center gap-2">
              <strong class="font-medium">{sr.role}</strong>
              <Badge variant="outline">{sr.kind}</Badge>
              <code class="text-xs">{sr.exampleRef}</code>
            </div>
            <p class={hint}>{sr.provisioningNote}</p>
          </div>
        {/each}
      </div>
    </div>

    <div class="grid gap-2">
      <h3 class="text-[15px]">Owner checklist</h3>
      <ol class="grid gap-1.5 text-sm">
        {#each template.ownerChecklist as item}
          <li class="flex flex-wrap items-start gap-2 rounded-lg border px-3 py-2">
            <Badge variant={item.completed ? 'success' : item.required ? 'warning' : 'outline'}>
              {item.completed ? 'Done' : item.required ? 'Required' : 'Optional'}
            </Badge>
            <div class="min-w-0 flex-1">
              <div class="font-medium">{item.title}</div>
              <p class={hint}>{item.detail}</p>
            </div>
          </li>
        {/each}
      </ol>
    </div>

    <div class="grid gap-1.5">
      <h3 class="text-[15px]">Template snippet (placeholder values only)</h3>
      <pre class={code}>{template.renderedTemplate}</pre>
    </div>
  {/if}
</Card.Root>
