<script lang="ts">
  import './theme.css';
  import { AuthError, login, setup } from './auth';
  import { Button } from '#lib/components/ui/button/index.ts';
  import { Input } from '#lib/components/ui/input/index.ts';
  import { Label } from '#lib/components/ui/label/index.ts';
  import * as Card from '#lib/components/ui/card/index.ts';
  import Notice from '#lib/components/Notice.svelte';
  import { cn } from '#lib/utils.ts';

  const field = 'grid gap-2 text-[13px] text-neutral-300';

  let {
    setupRequired,
    onSignedIn,
    overlay = false,
  }: { setupRequired: boolean; onSignedIn: () => void; overlay?: boolean } = $props();

  let password = $state('');
  let confirm = $state('');
  let token = $state('');
  let name = $state('');
  let error = $state('');
  let busy = $state(false);

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    error = '';
    if (setupRequired && password !== confirm) {
      error = 'The passwords do not match.';
      return;
    }
    busy = true;
    try {
      if (setupRequired) await setup(token.trim(), password, name);
      else await login(password);
      password = confirm = token = '';
      onSignedIn();
    } catch (err) {
      error = err instanceof AuthError ? err.message : 'Sign-in failed.';
    } finally {
      busy = false;
    }
  }
</script>

<div
  class={cn(
    'grid min-h-screen place-items-center bg-background p-4',
    overlay && 'fixed inset-0 z-[100] min-h-0 bg-background/90 backdrop-blur-sm',
  )}
>
  <Card.Root class="w-full max-w-105 px-6">
    <form class="flex flex-col gap-3.5" onsubmit={submit} aria-labelledby="auth-title">
      <strong class="font-semibold text-link">Black Shores</strong>
      {#if setupRequired}
        <h1 id="auth-title" class="text-[22px]">Set up the owner account</h1>
        <p class="leading-relaxed text-muted-foreground">
          Run <code>black-shores create-setup-token</code> on the server and paste the token here. It works
          once and expires.
        </p>
        <Label class={field}>Setup token<Input required autocomplete="off" bind:value={token} /></Label>
        <Label class={field}>
          Your name <small class="text-muted-foreground">(optional)</small><Input
            autocomplete="name"
            bind:value={name}
          />
        </Label>
        <Label class={field}>
          New password<Input
            required
            type="password"
            minlength={12}
            autocomplete="new-password"
            bind:value={password}
          />
        </Label>
        <Label class={field}>
          Confirm password<Input
            required
            type="password"
            minlength={12}
            autocomplete="new-password"
            bind:value={confirm}
          />
        </Label>
      {:else}
        <h1 id="auth-title" class="text-[22px]">{overlay ? 'Your session ended' : 'Sign in'}</h1>
        {#if overlay}<p class="text-muted-foreground">
            Sign in again to continue. Unsaved drafts on this page are kept.
          </p>{/if}
        <input type="text" name="username" value="owner" autocomplete="username" hidden readonly />
        <Label class={field}>
          Password<Input
            required
            type="password"
            autocomplete="current-password"
            bind:value={password}
          />
        </Label>
      {/if}
      {#if error}<Notice tone="danger" role="alert">{error}</Notice>{/if}
      <Button type="submit" size="lg" disabled={busy}>
        {busy ? 'Signing in…' : setupRequired ? 'Create account' : 'Sign in'}
      </Button>
    </form>
  </Card.Root>
</div>
