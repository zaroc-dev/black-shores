<script lang="ts">
  // Connect the coordinator in both directions from the browser (ADR-0023): Black Shores →
  // coordinator with its address and API key, coordinator → Black Shores with a token.
  import { onMount } from 'svelte';
  import Copy from '@lucide/svelte/icons/copy';
  import Check from '@lucide/svelte/icons/check';
  import { AuthError } from './auth';
  import {
    disconnect,
    getConnection,
    hermesSnippet,
    issueAccess,
    revokeAccess,
    saveConnection,
    testConnection,
    type ConnectionCheck,
    type CoordinatorConnection,
  } from './coordinator';
  import { newIdempotencyKey } from './dataSource';
  import type { Workspace } from './workspace.svelte';
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Input } from '#lib/components/ui/input/index.ts';
  import { Label } from '#lib/components/ui/label/index.ts';
  import { Badge } from '#lib/components/ui/badge/index.ts';
  import * as Card from '#lib/components/ui/card/index.ts';
  import Notice from '#lib/components/Notice.svelte';

  let { ui }: { ui: Workspace } = $props();

  const field = 'grid min-w-0 flex-1 gap-2 text-[13px] text-neutral-300';
  const muted = 'leading-relaxed text-muted-foreground';
  const code =
    'block rounded-md bg-neutral-950/60 px-3 py-2 font-mono text-xs whitespace-pre-wrap text-foreground [overflow-wrap:anywhere]';

  let conn = $state<CoordinatorConnection | null>(null);
  let url = $state('http://127.0.0.1:8642');
  let apiKey = $state('');
  let check = $state<ConnectionCheck | null>(null);
  let error = $state('');
  let busy = $state(false);
  let token = $state('');
  let confirmReplace = $state(false);
  let copied = $state('');
  /** Kept while a token request is unconfirmed, so a retry replays instead of rotating twice. */
  let issueKey = '';

  const name = $derived(conn?.name || ui.data.coordinatorName || 'Shorekeeper');
  const mcpUrl = $derived(conn?.mcpUrl || `${location.origin}/api/mcp`);

  function apply(next: CoordinatorConnection) {
    conn = next;
    if (next.url) url = next.url;
  }

  async function run(action: () => Promise<void>) {
    error = '';
    busy = true;
    try {
      await action();
    } catch (err) {
      error = err instanceof AuthError ? err.message : 'The request failed.';
    } finally {
      busy = false;
    }
  }

  onMount(() => run(async () => apply((await getConnection()).connection)));

  const save = (e: SubmitEvent) => {
    e.preventDefault();
    return run(async () => {
      const res = await saveConnection(url, apiKey);
      apply(res.connection);
      check = res.check ?? null;
      apiKey = '';
      await ui.reloadConversations().catch(() => {});
    });
  };

  const test = () =>
    run(async () => {
      const res = await testConnection();
      apply(res.connection);
      check = res.check ?? null;
    });

  const unlink = () =>
    run(async () => {
      apply((await disconnect()).connection);
      check = null;
      await ui.reloadConversations().catch(() => {});
    });

  const issue = () =>
    run(async () => {
      if (!conn) return;
      issueKey ||= newIdempotencyKey();
      const res = await issueAccess(conn.access.generation, issueKey);
      issueKey = '';
      token = res.token;
      confirmReplace = false;
      apply((await getConnection()).connection);
    });

  const revoke = () =>
    run(async () => {
      apply((await revokeAccess()).connection);
      token = '';
    });

  async function copy(label: string, text: string) {
    try {
      await navigator.clipboard.writeText(text);
      copied = label;
      setTimeout(() => (copied === label ? (copied = '') : null), 2000);
    } catch {
      error = 'Copying was blocked by the browser. Select the text and copy it manually.';
    }
  }

  function outcome(c: ConnectionCheck) {
    if (!c.reachable) return { tone: 'danger' as const, text: `${name} is unreachable. ${c.detail}` };
    if (c.authorized === false)
      return { tone: 'danger' as const, text: `${name} answered but refused the API key.` };
    if (c.authorized) return { tone: 'success' as const, text: `Connected to ${name}.` };
    return { tone: 'warning' as const, text: c.detail };
  }
</script>

<Card.Root class="mt-3 max-w-190 gap-4 px-5" role="region" aria-labelledby="coordinator-title">
  <div class="flex flex-wrap items-center gap-2">
    <h2 id="coordinator-title" class="text-[19px]">{name} · coordinator</h2>
    {#if conn?.adapter}
      <Badge variant={conn.online ? 'success' : 'warning'}>
        {conn.online ? 'Online' : 'Not reachable'}
      </Badge>
    {:else if conn}<Badge variant="outline">Not connected</Badge>{/if}
  </div>

  {#if !conn}
    <p class={muted} role="status">{error || 'Loading…'}</p>
  {:else}
    <section class="flex flex-col gap-3" aria-labelledby="coordinator-send">
      <h3 id="coordinator-send" class="text-[15px]">Messages to {name}</h3>
      {#if conn.source === 'environment'}
        <Notice tone="neutral" role="note">
          Set by the server configuration{conn.url ? ` (${conn.url})` : ''}. Change it there, or remove
          <code>BS_COORDINATOR</code> from the server's environment to manage it here.
        </Notice>
        <Button variant="outline" class="self-start" disabled={busy} onclick={test}>
          Test connection
        </Button>
      {:else if !conn.configDirSet}
        <Notice tone="warning" role="note">
          The server needs a configuration directory to store the API key. Set
          <code>BS_CONFIG_DIR</code> to a private directory and restart Black Shores.
        </Notice>
      {:else}
        <p class={muted}>
          Black Shores sends your Home conversations to Hermes Agent's API server. Enable it in Hermes' <code>
            .env
          </code>
          with <code>API_SERVER_ENABLED=true</code> and an
          <code>API_SERVER_KEY</code> of at least 16 characters, then enter the same key here. The key is stored
          on the server and never shown again.
        </p>
        <form class="flex flex-col gap-3" onsubmit={save}>
          <Label class={field}>
            Hermes API address<Input
              required
              type="url"
              autocomplete="off"
              placeholder="http://127.0.0.1:8642"
              bind:value={url}
            />
          </Label>
          <Label class={field}>
            API key<Input
              type="password"
              autocomplete="off"
              required={!conn.keyStored}
              placeholder={conn.keyStored ? 'Stored · leave empty to keep it' : 'API_SERVER_KEY'}
              bind:value={apiKey}
            />
          </Label>
          <div class="flex flex-wrap items-center gap-2">
            <Button type="submit" disabled={busy}>
              {conn.source === 'browser' ? 'Save and test' : 'Connect'}
            </Button>
            {#if conn.source === 'browser'}
              <Button variant="outline" disabled={busy} onclick={test}>Test again</Button>
              <Button variant="destructive" disabled={busy} onclick={unlink}>Disconnect</Button>
            {/if}
          </div>
        </form>
      {/if}
      {#if check}
        {@const o = outcome(check)}
        <Notice tone={o.tone} role="status">{o.text}</Notice>
      {/if}
    </section>

    <section
      class="flex flex-col gap-3 border-t border-border/60 pt-4"
      aria-labelledby="coordinator-access"
    >
      <h3 id="coordinator-access" class="text-[15px]">{name}'s access to Black Shores</h3>
      <p class={muted}>
        With a token, {name} can read projects, issues, events and the inbox, and create specialists through
        the Black Shores MCP server. Every action is checked against your project policies.
      </p>
      {#if conn.access.activeTokens > 0}
        <p class="text-sm" role="status">
          Access granted{conn.access.issuedAt
            ? ` on ${new Date(conn.access.issuedAt).toLocaleString()}`
            : ''}.
        </p>
      {:else}
        <p class="text-sm text-muted-foreground" role="status">
          {conn.access.bound ? 'Access was revoked.' : 'No access granted yet.'}
        </p>
      {/if}

      {#if token}
        <Notice tone="warning" role="alert">
          Copy this token now. It is shown only once; issuing another replaces it.
        </Notice>
        <div class="flex flex-col gap-1.5">
          <div class="flex items-center justify-between text-xs text-muted-foreground">
            Add to Hermes' <code>~/.hermes/.env</code>
            <Button variant="ghost" size="xs" onclick={() => copy('env', `BLACK_SHORES_TOKEN=${token}`)}>
              {#if copied === 'env'}<Check />Copied{:else}<Copy />Copy{/if}
            </Button>
          </div>
          <code class={code} aria-label="Token line">BLACK_SHORES_TOKEN={token}</code>
        </div>
        <div class="flex flex-col gap-1.5">
          <div class="flex items-center justify-between text-xs text-muted-foreground">
            Add to Hermes' <code>~/.hermes/config.yaml</code>, then restart its gateway
            <Button variant="ghost" size="xs" onclick={() => copy('yaml', hermesSnippet(mcpUrl))}>
              {#if copied === 'yaml'}<Check />Copied{:else}<Copy />Copy{/if}
            </Button>
          </div>
          <code class={code} aria-label="Hermes configuration">{hermesSnippet(mcpUrl)}</code>
        </div>
        <p class="text-xs text-muted-foreground">
          The address assumes Hermes runs on the same machine as the Black Shores API. Otherwise use
          {location.origin}/api/mcp.
        </p>
      {/if}

      <div class="flex flex-wrap items-center gap-2">
        {#if conn.access.activeTokens > 0}
          {#if confirmReplace}
            <span class="text-sm text-muted-foreground">The current token stops working.</span>
            <Button disabled={busy} onclick={issue}>Replace token</Button>
            <Button variant="outline" onclick={() => (confirmReplace = false)}>Cancel</Button>
          {:else}
            <Button variant="outline" disabled={busy} onclick={() => (confirmReplace = true)}>
              Replace token…
            </Button>
            <Button variant="destructive" disabled={busy} onclick={revoke}>Revoke access</Button>
          {/if}
        {:else}
          <Button disabled={busy} onclick={issue}>Give {name} access</Button>
        {/if}
      </div>
    </section>
    {#if error}<Notice tone="danger" role="alert">{error}</Notice>{/if}
  {/if}
</Card.Root>
