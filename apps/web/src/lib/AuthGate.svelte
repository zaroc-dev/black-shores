<script lang="ts">
  import { onMount } from 'svelte';
  import App from './App.svelte';
  import AuthScreen from './AuthScreen.svelte';
  import { AuthError, getSession, UNAUTHENTICATED_EVENT, type SessionState } from './auth';
  import type { DataSource } from './dataSource';

  let { source }: { source: DataSource } = $props();
  let session = $state<SessionState | null>(null);
  let failure = $state('');
  // Once the workspace has loaded, an expired session shows a sign-in overlay instead of
  // unmounting the app, so drafts and navigation survive re-authentication.
  let entered = $state(false);
  let expired = $state(false);

  async function probe() {
    failure = '';
    try {
      session = await getSession();
      if (session.authenticated) {
        entered = true;
        expired = false;
      }
    } catch (err) {
      // An unreachable or failing API is not a sign-in problem: the workspace shows its own
      // offline state and retry, and a later 401 brings up the sign-in overlay.
      if (err instanceof AuthError && err.status >= 400 && err.status < 500) failure = err.message;
      else entered = true;
    }
  }

  onMount(() => {
    void probe();
    const lost = () => {
      if (entered) expired = true;
      else void probe();
    };
    window.addEventListener(UNAUTHENTICATED_EVENT, lost);
    return () => window.removeEventListener(UNAUTHENTICATED_EVENT, lost);
  });
</script>

{#if entered}
  <App {source} ownerName={session?.actor?.name ?? ''} />
  {#if expired}<AuthScreen setupRequired={false} overlay onSignedIn={probe} />{/if}
{:else if session && !session.authenticated}
  <AuthScreen setupRequired={session.setupRequired} onSignedIn={probe} />
{:else if failure}
  <div class="gate" role="alert">
    <p>{failure}</p>
    <button class="secondary" onclick={probe}>Retry</button>
  </div>
{/if}

<style>
  .gate {
    min-height: 100vh;
    display: grid;
    place-content: center;
    gap: 12px;
    justify-items: center;
    background: var(--base);
    color: var(--text);
  }
</style>
