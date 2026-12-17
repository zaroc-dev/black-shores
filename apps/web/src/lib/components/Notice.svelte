<script lang="ts">
  import type { Snippet } from 'svelte';
  import type { HTMLAttributes } from 'svelte/elements';
  import { cn } from '#lib/utils.ts';

  // A tinted inline message. The caller sets the live-region role (note, status or alert).
  let {
    tone = 'warning',
    class: className,
    children,
    ...rest
  }: HTMLAttributes<HTMLElement> & {
    tone?: 'warning' | 'info' | 'success' | 'danger' | 'neutral';
    children: Snippet;
  } = $props();
  const tones = {
    warning: 'border-amber-800 bg-warning-subtle text-amber-100',
    info: 'border-ocean-800 bg-info-subtle text-ocean-100',
    success: 'border-green-800 bg-success-subtle text-green-100',
    danger: 'border-red-800 bg-danger-subtle text-red-100',
    neutral: 'border-border bg-card text-foreground',
  };
</script>

<p
  class={cn(
    'm-0 rounded-lg border px-3 py-2.5 text-[13px] leading-relaxed [overflow-wrap:anywhere]',
    tones[tone],
    className,
  )}
  {...rest}
>
  {@render children()}
</p>
