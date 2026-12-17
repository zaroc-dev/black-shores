<script lang="ts">
  import {
    ForgeError,
    getProjectForgeSettings,
    listCredentialBindings,
    listForgeAccounts,
    updateProjectForgeSettings,
    type ForgeAccount,
    type ForgeProvider,
    type ProjectForgeSettingsData,
    type RedactedCredentialBinding,
    type SetupMode,
  } from './forge';
  import { newIdempotencyKey } from './dataSource';
  import ForgeSetupTemplate from './ForgeSetupTemplate.svelte';
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Input } from '#lib/components/ui/input/index.ts';
  import { Label } from '#lib/components/ui/label/index.ts';
  import { Badge } from '#lib/components/ui/badge/index.ts';
  import { Checkbox } from '#lib/components/ui/checkbox/index.ts';
  import * as Card from '#lib/components/ui/card/index.ts';
  import { NativeSelect, NativeSelectOption } from '#lib/components/ui/native-select/index.ts';
  import Notice from '#lib/components/Notice.svelte';

  let { projectKey, archived = false }: { projectKey: string; archived?: boolean } = $props();

  const field = 'grid min-w-0 flex-1 gap-1.5 text-[13px] text-neutral-300';
  const hint = 'text-xs text-muted-foreground';

  let settings = $state<ProjectForgeSettingsData | null>(null);
  let accounts = $state<ForgeAccount[]>([]);
  let bindings = $state<RedactedCredentialBinding[]>([]);
  let loading = $state(false);
  let unavailable = $state(false);
  let busy = $state(false);
  let error = $state('');
  let savedNote = $state('');

  let accountId = $state('');
  let forgeBindingId = $state('');
  let gitBindingId = $state('');
  let repositoryPath = $state('');
  let setupMode = $state<SetupMode>('gh_cli');
  let assignmentIntakeEnabled = $state(false);
  let mentionIntakeEnabled = $state(false);
  let webhookSecretRef = $state('');
  let callbackVerified = $state(false);
  let loadedKey = '';

  const selectedAccount = $derived(accounts.find((a) => a.id === accountId) ?? null);
  const effectiveProvider = $derived<ForgeProvider>(selectedAccount?.provider ?? 'github');
  const cliBindings = $derived(
    bindings.filter((b) => b.accountId === accountId && b.bindingRole === 'forge_cli'),
  );
  const gitBindings = $derived(
    bindings.filter(
      (b) => b.accountId === accountId && (b.bindingRole === 'git_ssh' || b.bindingRole === 'git_https'),
    ),
  );
  const modeOptions = $derived<{ value: SetupMode; label: string }[]>(
    effectiveProvider === 'gitlab'
      ? [
          { value: 'glab_cli', label: 'Isolated glab CLI' },
          { value: 'gitlab_token', label: 'GitLab Project/Group Token + Webhook' },
        ]
      : [
          { value: 'gh_cli', label: 'Isolated gh CLI' },
          { value: 'github_app', label: 'GitHub App + Webhook' },
        ],
  );

  $effect(() => {
    const valid = modeOptions.map((m) => m.value);
    if (!valid.includes(setupMode)) {
      setupMode = valid[0];
    }
  });

  function apply(data: ProjectForgeSettingsData) {
    settings = data;
    accountId = data.account?.id ?? '';
    forgeBindingId = data.forgeBinding?.id ?? '';
    gitBindingId = data.gitBinding?.id ?? '';
    repositoryPath = data.repositoryPath ?? '';
    setupMode = data.setupMode;
    assignmentIntakeEnabled = data.assignmentIntakeEnabled;
    mentionIntakeEnabled = data.mentionIntakeEnabled;
    webhookSecretRef = data.webhookSecretRef ?? '';
    callbackVerified = data.callbackVerified;
  }

  async function loadAll(key: string) {
    loading = true;
    unavailable = false;
    error = '';
    try {
      const [sRes, aRes, bRes] = await Promise.all([
        getProjectForgeSettings(key),
        listForgeAccounts(),
        listCredentialBindings(),
      ]);
      accounts = aRes.accounts;
      bindings = bRes.bindings;
      apply(sRes.settings);
    } catch (err) {
      if (err instanceof ForgeError && err.status === 404) {
        unavailable = true;
      } else {
        error = err instanceof Error ? err.message : 'Unable to load project forge settings.';
      }
    } finally {
      loading = false;
    }
  }

  $effect(() => {
    if (projectKey && projectKey !== loadedKey) {
      loadedKey = projectKey;
      savedNote = '';
      void loadAll(projectKey);
    }
  });

  async function save(e: SubmitEvent) {
    e.preventDefault();
    if (!settings || archived) return;
    error = '';
    savedNote = '';
    busy = true;
    try {
      const res = await updateProjectForgeSettings(projectKey, {
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: settings.version,
        accountId: accountId || null,
        forgeBindingId: forgeBindingId || null,
        gitBindingId: gitBindingId || null,
        repositoryPath: repositoryPath.trim(),
        setupMode,
        assignmentIntakeEnabled,
        mentionIntakeEnabled,
        webhookSecretRef: webhookSecretRef.trim() || null,
        callbackVerified,
      });
      apply(res.settings);
      savedNote = 'Forge settings saved.';
    } catch (err) {
      error = err instanceof Error ? err.message : 'Failed to save forge settings.';
      await loadAll(projectKey);
    } finally {
      busy = false;
    }
  }
</script>

{#if !unavailable}
  <Card.Root class="mt-3 max-w-190 gap-4 px-5" role="region" aria-label="Repository and forge identity">
    <div class="flex flex-wrap items-center justify-between gap-2">
      <h2 class="text-[19px]">Repository and forge identity</h2>
      {#if settings}
        <Badge variant={settings.setupBlocked ? 'warning' : 'success'}>
          {settings.setupBlocked
            ? `Setup blocked (${settings.setupBlockedReason || 'unverified'})`
            : 'Verified'}
        </Badge>
      {/if}
    </div>

    {#if loading && !settings}
      <p class={hint}>Loading repository forge settings…</p>
    {:else if settings}
      <p class="text-sm leading-relaxed text-muted-foreground">
        Configure an explicit forge account, Git author/committer identity, and redacted broker bindings
        for {projectKey}. Assignment intake is opt-in and defaults to off so personal assignments never
        auto-start agent work.
      </p>

      {#if selectedAccount}
        <div class="rounded-lg border px-3.5 py-2.5 text-xs text-muted-foreground">
          <div class="font-medium text-foreground">
            {selectedAccount.provider} · {selectedAccount.host} · {selectedAccount.accountLogin}
            ({selectedAccount.accountKind === 'dedicated_automation'
              ? 'Dedicated automation'
              : 'Existing personal'})
          </div>
          <div>
            Git author: {selectedAccount.gitAuthorName} &lt;{selectedAccount.gitAuthorEmail}&gt;
          </div>
          <div>
            Git committer: {selectedAccount.gitCommitterName} &lt;{selectedAccount.gitCommitterEmail}&gt;
          </div>
          {#if selectedAccount.accountKind === 'existing_personal'}
            <div class="mt-1 text-amber-300">
              Personal account selected: keep assignment intake off unless you explicitly opt in.
            </div>
          {/if}
        </div>
      {/if}

      <form class="flex flex-col gap-3" onsubmit={save}>
        <div class="flex flex-wrap gap-3">
          <Label class={field}>
            Selected forge account
            <NativeSelect
              class="w-full"
              aria-label="Selected forge account"
              disabled={busy || archived}
              bind:value={accountId}
              onchange={() => {
                forgeBindingId = '';
                gitBindingId = '';
              }}
            >
              <NativeSelectOption value="">None (unconfigured)</NativeSelectOption>
              {#each accounts as acct (acct.id)}
                <NativeSelectOption value={acct.id}>
                  {acct.accountLogin} ({acct.provider} · {acct.host})
                </NativeSelectOption>
              {/each}
            </NativeSelect>
          </Label>
          <Label class={field}>
            Repository path
            <Input
              placeholder="owner/repo"
              aria-label="Repository path"
              disabled={busy || archived}
              bind:value={repositoryPath}
            />
          </Label>
        </div>

        <div class="flex flex-wrap gap-3">
          <Label class={field}>
            Integration mode
            <NativeSelect
              class="w-full"
              aria-label="Project integration mode"
              disabled={busy || archived}
              bind:value={setupMode}
            >
              {#each modeOptions as opt (opt.value)}
                <NativeSelectOption value={opt.value}>{opt.label}</NativeSelectOption>
              {/each}
            </NativeSelect>
          </Label>
          <Label class={field}>
            Forge CLI binding
            <NativeSelect
              class="w-full"
              aria-label="Forge CLI binding"
              disabled={busy || archived || !accountId}
              bind:value={forgeBindingId}
            >
              <NativeSelectOption value="">None</NativeSelectOption>
              {#each cliBindings as b (b.id)}
                <NativeSelectOption value={b.id}>
                  {b.label} ({b.status})
                </NativeSelectOption>
              {/each}
            </NativeSelect>
          </Label>
          <Label class={field}>
            Git transport binding
            <NativeSelect
              class="w-full"
              aria-label="Git transport binding"
              disabled={busy || archived || !accountId}
              bind:value={gitBindingId}
            >
              <NativeSelectOption value="">None</NativeSelectOption>
              {#each gitBindings as b (b.id)}
                <NativeSelectOption value={b.id}>
                  {b.label} ({b.bindingRole} · {b.status})
                </NativeSelectOption>
              {/each}
            </NativeSelect>
          </Label>
        </div>

        <div class="flex flex-wrap gap-3">
          <Label class={field}>
            Webhook secret reference (optional)
            <Input
              placeholder="ref://agenix/forge/webhook-secret"
              aria-label="Project webhook secret reference"
              disabled={busy || archived}
              bind:value={webhookSecretRef}
            />
          </Label>
        </div>

        <Label class="font-normal">
          <Checkbox
            disabled={busy || archived || !accountId || !repositoryPath.trim()}
            bind:checked={assignmentIntakeEnabled}
          />
          Import issues assigned to the selected forge account (opt-in)
        </Label>
        <Label class="font-normal">
          <Checkbox
            disabled={busy || archived || !accountId || !repositoryPath.trim()}
            bind:checked={mentionIntakeEnabled}
          />
          Allow authorized mentions to request intake (opt-in)
        </Label>
        <Label class="font-normal">
          <Checkbox disabled={busy || archived} bind:checked={callbackVerified} />
          Webhook callback signature verified by owner
        </Label>

        {#if error}
          <Notice tone="danger" role="alert">{error}</Notice>
        {/if}
        {#if savedNote}
          <Notice tone="success" role="status">{savedNote}</Notice>
        {/if}

        <div class="flex items-center gap-2.5 pt-1">
          <Button type="submit" disabled={busy || archived}>Save forge settings</Button>
          <small class={hint}>
            Manage accounts and redacted bindings under Infrastructure → Credentials.
          </small>
        </div>
      </form>
    {/if}
  </Card.Root>

  {#if settings}
    <ForgeSetupTemplate
      provider={effectiveProvider}
      mode={setupMode}
      {projectKey}
      allowSelection={false}
    />
  {/if}
{/if}
