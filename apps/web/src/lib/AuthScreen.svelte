<script lang="ts">
  import './theme.css';
  import { AuthError, login, setup } from './auth';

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

<div class="auth" class:overlay>
  <form class="panel stack" onsubmit={submit} aria-labelledby="auth-title">
    <strong class="brand">Black Shores</strong>
    {#if setupRequired}
      <h1 id="auth-title">Set up the owner account</h1>
      <p>
        Run <code>black-shores create-setup-token</code> on the server and paste the token here. It works once
        and expires.
      </p>
      <label>Setup token<input required autocomplete="off" bind:value={token} /></label>
      <label>Your name <small>(optional)</small><input autocomplete="name" bind:value={name} /></label>
      <label>
        New password<input
          required
          type="password"
          minlength="12"
          autocomplete="new-password"
          bind:value={password}
        />
      </label>
      <label>
        Confirm password<input
          required
          type="password"
          minlength="12"
          autocomplete="new-password"
          bind:value={confirm}
        />
      </label>
    {:else}
      <h1 id="auth-title">{overlay ? 'Your session ended' : 'Sign in'}</h1>
      {#if overlay}<p>Sign in again to continue. Unsaved drafts on this page are kept.</p>{/if}
      <input type="text" name="username" value="owner" autocomplete="username" hidden readonly />
      <label>
        Password<input required type="password" autocomplete="current-password" bind:value={password} />
      </label>
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <button class="primary" type="submit" disabled={busy}>
      {busy ? 'Signing in…' : setupRequired ? 'Create account' : 'Sign in'}
    </button>
  </form>
</div>

<style>
  .auth {
    min-height: 100vh;
    display: grid;
    place-items: center;
    padding: 16px;
    background: var(--base);
  }
  .overlay {
    position: fixed;
    inset: 0;
    z-index: 100;
    background: color-mix(in srgb, var(--base) 92%, transparent);
  }
  form {
    width: min(420px, 100%);
    gap: 14px;
  }
  h1 {
    font-size: 22px;
  }
  label {
    display: grid;
    gap: 6px;
  }
  .brand {
    color: var(--blue);
  }
  .error {
    color: #ff9b9b;
  }
  code {
    font-size: 12px;
  }
</style>
