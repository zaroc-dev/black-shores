<script lang="ts">
  import App from '../lib/App.svelte';
  import AuthGate from '../lib/AuthGate.svelte';
  import { createHttpDataSource } from '../lib/httpDataSource';
  import { createLocalDataSource } from '../lib/localDataSource';

  const localDemo =
    typeof window !== 'undefined' && new URLSearchParams(window.location.search).get('demo') === '1';
  const source = localDemo ? createLocalDataSource() : createHttpDataSource();
</script>

{#if localDemo}<App {source} />{:else}<AuthGate {source} />{/if}
