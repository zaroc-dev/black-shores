<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { HTMLButtonAttributes } from 'svelte/elements';
  import { cn } from '#lib/utils.ts';

  // A full-width row in a list. Clickable rows render a button; static rows render a div.
  let {
    class: className,
    children,
    onclick,
    ...rest
  }: HTMLButtonAttributes & { children: Snippet } = $props();
  const base =
    'flex w-full min-w-0 items-center gap-3 border-b border-border/70 px-2 py-3 text-left text-sm text-foreground [&_small]:text-xs [&_small]:text-muted-foreground';
</script>

{#if onclick}
  <button
    type="button"
    class={cn(
      base,
      'cursor-pointer rounded-md transition-colors hover:bg-muted/50 disabled:cursor-default disabled:opacity-50',
      className,
    )}
    {onclick}
    {...rest}
  >
    {@render children()}
  </button>
{:else}
  <div class={cn(base, className)}>{@render children()}</div>
{/if}
