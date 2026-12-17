<script lang="ts">
  import { onMount } from 'svelte';
  import KeyRound from '@lucide/svelte/icons/key-round';
  import ShieldCheck from '@lucide/svelte/icons/shield-check';
  import {
    createCredentialBinding,
    createForgeAccount,
    ForgeError,
    listCredentialBindings,
    listForgeAccounts,
    revokeCredentialBinding,
    rotateCredentialBinding,
    verifyCredentialBinding,
    type AccountKind,
    type BindingRole,
    type ForgeAccount,
    type ForgeProvider,
    type IntegrationMode,
    type RedactedCredentialBinding,
    type SecretRefKind,
    type SetupMode,
  } from './forge';
  import { newIdempotencyKey } from './dataSource';
  import ForgeSetupTemplate from './ForgeSetupTemplate.svelte';
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Input } from '#lib/components/ui/input/index.ts';
  import { Label } from '#lib/components/ui/label/index.ts';
  import { Badge } from '#lib/components/ui/badge/index.ts';
  import * as Card from '#lib/components/ui/card/index.ts';
  import { NativeSelect, NativeSelectOption } from '#lib/components/ui/native-select/index.ts';
  import Notice from '#lib/components/Notice.svelte';

  const field = 'grid min-w-0 flex-1 gap-1.5 text-[13px] text-neutral-300';
  const hint = 'text-xs text-muted-foreground';

  let accounts = $state<ForgeAccount[]>([]);
  let bindings = $state<RedactedCredentialBinding[]>([]);
  let loading = $state(true);
  let busy = $state(false);
  let error = $state('');
  let statusMessage = $state('');

  // Account form state (explicit values only — never silently inherited).
  let provider = $state<ForgeProvider>('github');
  let host = $state('');
  let accountKind = $state<AccountKind>('dedicated_automation');
  let expectedAccountId = $state('');
  let accountLogin = $state('');
  let gitAuthorName = $state('');
  let gitAuthorEmail = $state('');
  let gitCommitterName = $state('');
  let gitCommitterEmail = $state('');

  // Binding form state (redacted references only — raw secrets rejected).
  let bindAccountId = $state('');
  let bindLabel = $state('');
  let bindRole = $state<BindingRole>('forge_cli');
  let bindMode = $state<IntegrationMode>('gh_cli');
  let bindSecretRefKind = $state<SecretRefKind>('agenix_file');
  let bindSecretRef = $state('');
  let bindWebhookRef = $state('');
  let bindReposCsv = $state('');
  let bindCapsCsv = $state('read_issue, create_pr, comment_pr');
  let bindExpiresAt = $state('');

  // Inline rotation draft per binding ID.
  let rotateTargetId = $state('');
  let rotateRef = $state('');

  // Setup template selector state.
  let tplProvider = $state<ForgeProvider>('github');
  let tplMode = $state<SetupMode>('gh_cli');

  const selectedBindAccount = $derived(accounts.find((a) => a.id === bindAccountId));

  function allowedModesFor(acc: ForgeAccount | undefined, role: BindingRole): IntegrationMode[] {
    if (role === 'git_https') return ['git_https'];
    if (role === 'git_ssh') return ['git_ssh'];
    return acc?.provider === 'gitlab' ? ['glab_cli', 'gitlab_token'] : ['gh_cli', 'github_app'];
  }

  $effect(() => {
    if (!bindAccountId && accounts.length > 0) {
      bindAccountId = accounts[0].id;
    }
  });

  $effect(() => {
    const valid = allowedModesFor(selectedBindAccount, bindRole);
    if (!valid.includes(bindMode)) {
      bindMode = valid[0];
    }
  });

  async function reload() {
    loading = true;
    try {
      const [acctRes, bindRes] = await Promise.all([listForgeAccounts(), listCredentialBindings()]);
      accounts = acctRes.accounts;
      bindings = bindRes.bindings;
      if (accounts.length > 0 && !accounts.some((a) => a.id === bindAccountId)) {
        bindAccountId = accounts[0].id;
      }
    } catch (err) {
      error = err instanceof Error ? err.message : 'Unable to load forge credentials.';
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    void reload();
  });

  async function submitAccount(e: SubmitEvent) {
    e.preventDefault();
    error = '';
    statusMessage = '';
    busy = true;
    try {
      const res = await createForgeAccount({
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: 0,
        provider,
        host: host.trim(),
        accountKind,
        expectedAccountId: expectedAccountId.trim(),
        accountLogin: accountLogin.trim(),
        gitAuthorName: gitAuthorName.trim(),
        gitAuthorEmail: gitAuthorEmail.trim(),
        gitCommitterName: gitCommitterName.trim(),
        gitCommitterEmail: gitCommitterEmail.trim(),
      });
      host = '';
      expectedAccountId = '';
      accountLogin = '';
      gitAuthorName = '';
      gitAuthorEmail = '';
      gitCommitterName = '';
      gitCommitterEmail = '';
      bindAccountId = res.account.id;
      statusMessage = `Saved forge account ${res.account.accountLogin} (${res.account.host}).`;
      await reload();
    } catch (err) {
      error =
        err instanceof ForgeError || err instanceof Error
          ? err.message
          : 'Failed to save forge account.';
    } finally {
      busy = false;
    }
  }

  async function submitBinding(e: SubmitEvent) {
    e.preventDefault();
    if (!selectedBindAccount) return;
    error = '';
    statusMessage = '';
    busy = true;
    try {
      const repos = bindReposCsv
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean);
      const caps = bindCapsCsv
        .split(',')
        .map((s) => s.trim())
        .filter(Boolean);
      const res = await createCredentialBinding({
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: 0,
        accountId: selectedBindAccount.id,
        label: bindLabel.trim(),
        bindingRole: bindRole,
        integrationMode: bindMode,
        allowedHost: selectedBindAccount.host,
        secretRefKind: bindSecretRefKind,
        secretRef: bindSecretRef.trim(),
        webhookSecretRef: bindWebhookRef.trim() || null,
        permittedRepositories: repos,
        capabilities: caps,
        expiresAt: bindExpiresAt.trim() || null,
      });
      bindLabel = '';
      bindSecretRef = '';
      bindWebhookRef = '';
      bindExpiresAt = '';
      statusMessage = `Saved redacted binding "${res.binding.label}" (status: ${res.binding.status}).`;
      await reload();
    } catch (err) {
      error =
        err instanceof ForgeError || err instanceof Error ? err.message : 'Failed to create binding.';
    } finally {
      busy = false;
    }
  }

  async function runVerify(b: RedactedCredentialBinding) {
    error = '';
    statusMessage = '';
    busy = true;
    try {
      const res = await verifyCredentialBinding(b.id, newIdempotencyKey(), b.version);
      statusMessage = `Verified "${res.binding.label}" as ${res.binding.verifiedAccountLogin || res.binding.verifiedAccountId}.`;
      await reload();
    } catch (err) {
      error = err instanceof Error ? err.message : 'Verification failed.';
      await reload();
    } finally {
      busy = false;
    }
  }

  async function runRotate(b: RedactedCredentialBinding) {
    if (!rotateRef.trim()) return;
    error = '';
    statusMessage = '';
    busy = true;
    try {
      await rotateCredentialBinding(b.id, {
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: b.version,
        secretRef: rotateRef.trim(),
      });
      rotateTargetId = '';
      rotateRef = '';
      statusMessage = `Rotated "${b.label}". Re-verify before broker actions resume.`;
      await reload();
    } catch (err) {
      error = err instanceof Error ? err.message : 'Rotation failed.';
      await reload();
    } finally {
      busy = false;
    }
  }

  async function runRevoke(b: RedactedCredentialBinding) {
    error = '';
    statusMessage = '';
    busy = true;
    try {
      await revokeCredentialBinding(b.id, {
        idempotencyKey: newIdempotencyKey(),
        expectedVersion: b.version,
        reason: 'Revoked by owner in Credentials settings',
      });
      statusMessage = `Revoked "${b.label}". All future broker actions for this binding are blocked.`;
      await reload();
    } catch (err) {
      error = err instanceof Error ? err.message : 'Revocation failed.';
      await reload();
    } finally {
      busy = false;
    }
  }

  function statusVariant(status: RedactedCredentialBinding['status']) {
    if (status === 'verified') return 'success' as const;
    if (status === 'revoked' || status === 'mismatch' || status === 'expired')
      return 'destructive' as const;
    return 'warning' as const;
  }
</script>

<div class="flex flex-col gap-4" role="region" aria-label="Forge accounts and credential broker">
  {#if error}
    <Notice tone="danger" role="alert">{error}</Notice>
  {/if}
  {#if statusMessage}
    <Notice tone="success" role="status">{statusMessage}</Notice>
  {/if}

  <Card.Root class="max-w-220 gap-4 px-5">
    <div class="flex flex-wrap items-center gap-2">
      <h2 class="text-[19px]">Forge accounts and Git identity</h2>
      <Badge variant="outline">{accounts.length}</Badge>
    </div>
    <p class="text-sm leading-relaxed text-muted-foreground">
      Recommend a dedicated automation account. Existing personal accounts are allowed when explicitly
      selected with opt-in intake. Personal CLI logins and global Git config are never inherited.
    </p>

    {#if loading && accounts.length === 0}
      <p class={hint}>Loading forge accounts…</p>
    {:else if accounts.length > 0}
      <div class="grid gap-2">
        {#each accounts as acct (acct.id)}
          <div class="rounded-lg border px-3.5 py-2.5 text-sm">
            <div class="flex flex-wrap items-center gap-2">
              <strong class="font-medium">{acct.accountLogin}</strong>
              <Badge variant="outline">{acct.provider}</Badge>
              <Badge variant={acct.accountKind === 'dedicated_automation' ? 'info' : 'warning'}>
                {acct.accountKind === 'dedicated_automation'
                  ? 'Dedicated automation'
                  : 'Existing personal'}
              </Badge>
              <span class={hint}>
                {acct.host} · expected ID <code>{acct.expectedAccountId}</code>
              </span>
            </div>
            <p class="mt-1 text-xs text-muted-foreground">
              Git author: {acct.gitAuthorName} &lt;{acct.gitAuthorEmail}&gt; · Git committer: {acct.gitCommitterName}
              &lt;{acct.gitCommitterEmail}&gt;
            </p>
          </div>
        {/each}
      </div>
    {:else}
      <p class={hint}>No forge accounts configured yet.</p>
    {/if}

    <form class="flex flex-col gap-3 border-t border-border/60 pt-4" onsubmit={submitAccount}>
      <h3 class="text-[15px]">Add explicit forge account</h3>
      <div class="flex flex-wrap gap-3">
        <Label class={field}>
          Forge provider
          <NativeSelect class="w-full" aria-label="Forge provider" bind:value={provider}>
            <NativeSelectOption value="github">GitHub</NativeSelectOption>
            <NativeSelectOption value="gitlab">GitLab</NativeSelectOption>
          </NativeSelect>
        </Label>
        <Label class={field}>
          Forge host
          <Input required placeholder="github.example.test" aria-label="Forge host" bind:value={host} />
        </Label>
        <Label class={field}>
          Account kind
          <NativeSelect class="w-full" aria-label="Account kind" bind:value={accountKind}>
            <NativeSelectOption value="dedicated_automation">
              Dedicated automation (recommended)
            </NativeSelectOption>
            <NativeSelectOption value="existing_personal">
              Existing personal (opt-in intake)
            </NativeSelectOption>
          </NativeSelect>
        </Label>
      </div>
      <div class="flex flex-wrap gap-3">
        <Label class={field}>
          Expected account ID
          <Input
            required
            placeholder="Stable remote numeric/node ID"
            aria-label="Expected account ID"
            bind:value={expectedAccountId}
          />
        </Label>
        <Label class={field}>
          Account login
          <Input
            required
            placeholder="automation-bot"
            aria-label="Account login"
            bind:value={accountLogin}
          />
        </Label>
      </div>
      <div class="flex flex-wrap gap-3">
        <Label class={field}>
          Git author name
          <Input required aria-label="Git author name" bind:value={gitAuthorName} />
        </Label>
        <Label class={field}>
          Git author email
          <Input required type="email" aria-label="Git author email" bind:value={gitAuthorEmail} />
        </Label>
      </div>
      <div class="flex flex-wrap gap-3">
        <Label class={field}>
          Git committer name
          <Input required aria-label="Git committer name" bind:value={gitCommitterName} />
        </Label>
        <Label class={field}>
          Git committer email
          <Input required type="email" aria-label="Git committer email" bind:value={gitCommitterEmail} />
        </Label>
      </div>
      <div class="flex items-center">
        <Button type="submit" disabled={busy}>Add forge account</Button>
      </div>
    </form>
  </Card.Root>

  <Card.Root class="max-w-220 gap-4 px-5">
    <div class="flex flex-wrap items-center gap-2">
      <KeyRound class="size-4 text-muted-foreground" />
      <h2 class="text-[19px]">Redacted credential bindings</h2>
      <Badge variant="outline">{bindings.length}</Badge>
    </div>
    <p class="text-sm leading-relaxed text-muted-foreground">
      Store only secret references (e.g. <code>ref://agenix/...</code>, <code>/run/secrets/...</code>, or
      isolated broker CLI profiles). Raw secret values are rejected and never returned through the API.
      Git transport credentials (<code>git_ssh</code> / <code>git_https</code>) are bound separately from
      forge CLI logins.
    </p>

    {#if bindings.length > 0}
      <div class="grid gap-2.5">
        {#each bindings as b (b.id)}
          <div class="flex flex-col gap-2 rounded-lg border px-3.5 py-3 text-sm">
            <div class="flex flex-wrap items-center gap-2">
              <ShieldCheck class="size-4 text-muted-foreground" />
              <strong class="font-medium">{b.label}</strong>
              <Badge variant={statusVariant(b.status)}>{b.status}</Badge>
              <Badge variant="outline">{b.bindingRole} · {b.integrationMode}</Badge>
              {#if b.setupBlocked}
                <Badge variant="warning">Setup blocked ({b.setupBlockedReason || 'unverified'})</Badge>
              {/if}
            </div>
            <div class="grid gap-0.5 text-xs text-muted-foreground">
              <span>
                Host: <code>{b.allowedHost}</code> · Expected account: <code>{b.expectedAccountId}</code>
                ({b.accountLogin})
              </span>
              <span>
                Secret ref ({b.secretRefKind}): <code>{b.secretRef}</code>
                {#if b.webhookSecretRef}
                  · Webhook ref: <code>{b.webhookSecretRef}</code>
                {/if}
              </span>
              <span>
                Repos: {b.permittedRepositories.join(', ') || 'none'} · Capabilities:
                {b.capabilities.join(', ') || 'none'}
              </span>
              <span>
                v{b.version} · Rotations: {b.rotationCount}
                {#if b.verifiedAt}
                  · Verified: {new Date(b.verifiedAt).toLocaleString()}
                {/if}
                {#if b.lastUsedAt}
                  · Last used: {new Date(b.lastUsedAt).toLocaleString()}
                {/if}
                {#if b.revokedAt}
                  · Revoked: {new Date(b.revokedAt).toLocaleString()}
                {/if}
              </span>
              {#if b.lastError}
                <span class="text-red-300">Last error: {b.lastError}</span>
              {/if}
            </div>
            {#if b.status !== 'revoked'}
              <div class="flex flex-wrap items-center gap-2 pt-1">
                <Button
                  size="sm"
                  disabled={busy}
                  aria-label={'Verify ' + b.label}
                  onclick={() => void runVerify(b)}
                >
                  Verify
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  disabled={busy}
                  onclick={() => {
                    rotateTargetId = rotateTargetId === b.id ? '' : b.id;
                    rotateRef = b.secretRef;
                  }}
                >
                  Rotate ref
                </Button>
                <Button
                  size="sm"
                  variant="destructive"
                  disabled={busy}
                  aria-label={'Revoke ' + b.label}
                  onclick={() => void runRevoke(b)}
                >
                  Revoke
                </Button>
              </div>
              {#if rotateTargetId === b.id}
                <div class="mt-1 flex flex-wrap items-center gap-2">
                  <Input
                    class="max-w-80"
                    placeholder="New secret reference"
                    aria-label={'New secret reference for ' + b.label}
                    bind:value={rotateRef}
                  />
                  <Button
                    size="sm"
                    disabled={busy || !rotateRef.trim()}
                    onclick={() => void runRotate(b)}
                  >
                    Save rotation
                  </Button>
                </div>
              {/if}
            {/if}
          </div>
        {/each}
      </div>
    {:else if !loading}
      <p class={hint}>No credential bindings configured yet. All forge writes remain blocked.</p>
    {/if}

    {#if accounts.length > 0}
      <form class="flex flex-col gap-3 border-t border-border/60 pt-4" onsubmit={submitBinding}>
        <h3 class="text-[15px]">Add redacted credential binding</h3>
        <div class="flex flex-wrap gap-3">
          <Label class={field}>
            Forge account
            <NativeSelect class="w-full" aria-label="Binding forge account" bind:value={bindAccountId}>
              {#each accounts as acct (acct.id)}
                <NativeSelectOption value={acct.id}>
                  {acct.accountLogin} ({acct.provider} · {acct.host})
                </NativeSelectOption>
              {/each}
            </NativeSelect>
          </Label>
          <Label class={field}>
            Binding label
            <Input
              required
              placeholder="GitHub Bot CLI"
              aria-label="Binding label"
              bind:value={bindLabel}
            />
          </Label>
        </div>
        <div class="flex flex-wrap gap-3">
          <Label class={field}>
            Binding role
            <NativeSelect class="w-full" aria-label="Binding role" bind:value={bindRole}>
              <NativeSelectOption value="forge_cli">Forge CLI / API (forge_cli)</NativeSelectOption>
              <NativeSelectOption value="git_ssh">Git SSH transport (git_ssh)</NativeSelectOption>
              <NativeSelectOption value="git_https">Git HTTPS transport (git_https)</NativeSelectOption>
            </NativeSelect>
          </Label>
          <Label class={field}>
            Binding integration mode
            <NativeSelect class="w-full" aria-label="Binding integration mode" bind:value={bindMode}>
              {#each allowedModesFor(selectedBindAccount, bindRole) as m (m)}
                <NativeSelectOption value={m}>{m}</NativeSelectOption>
              {/each}
            </NativeSelect>
          </Label>
          <Label class={field}>
            Secret reference kind
            <NativeSelect
              class="w-full"
              aria-label="Secret reference kind"
              bind:value={bindSecretRefKind}
            >
              <NativeSelectOption value="agenix_file">agenix_file</NativeSelectOption>
              <NativeSelectOption value="sops_file">sops_file</NativeSelectOption>
              <NativeSelectOption value="broker_cli_profile">broker_cli_profile</NativeSelectOption>
              <NativeSelectOption value="env_ref">env_ref</NativeSelectOption>
              <NativeSelectOption value="fake_test_ref">fake_test_ref</NativeSelectOption>
            </NativeSelect>
          </Label>
        </div>
        <div class="flex flex-wrap gap-3">
          <Label class={field}>
            Secret reference
            <Input
              required
              placeholder="ref://agenix/forge/github-bot-token"
              aria-label="Secret reference"
              bind:value={bindSecretRef}
            />
          </Label>
          <Label class={field}>
            Webhook secret reference (optional)
            <Input
              placeholder="ref://agenix/forge/github-webhook-secret"
              aria-label="Webhook secret reference"
              bind:value={bindWebhookRef}
            />
          </Label>
        </div>
        <div class="flex flex-wrap gap-3">
          <Label class={field}>
            Permitted repositories (comma-separated)
            <Input
              placeholder="owner/repo"
              aria-label="Permitted repositories"
              bind:value={bindReposCsv}
            />
          </Label>
          <Label class={field}>
            Capabilities (comma-separated)
            <Input
              placeholder="read_issue, create_pr, comment_pr, push"
              aria-label="Capabilities"
              bind:value={bindCapsCsv}
            />
          </Label>
          <Label class={field}>
            Expires at (optional ISO-8601)
            <Input
              placeholder="2027-01-01T00:00:00Z"
              aria-label="Expires at"
              bind:value={bindExpiresAt}
            />
          </Label>
        </div>
        <div class="flex items-center">
          <Button type="submit" disabled={busy || !bindAccountId}>Add credential binding</Button>
        </div>
      </form>
    {/if}
  </Card.Root>

  <ForgeSetupTemplate bind:provider={tplProvider} bind:mode={tplMode} allowSelection />
</div>
