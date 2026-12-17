<script lang="ts">
  import { cn } from '#lib/utils.ts';

  let { name, size = 'sm' }: { name: string; size?: 'sm' | 'lg' } = $props();
  // Each specialist keeps a stable tone; unknown names fall back to ocean.
  const tones: Record<string, string> = {
    Mira: 'bg-violet-subtle text-violet',
    Kaito: 'bg-success-subtle text-success',
    Echo: 'bg-warning-subtle text-warning',
    Iris: 'bg-danger-subtle text-destructive',
    Pico: 'bg-info-subtle text-info',
  };
</script>

<span
  class={cn(
    'inline-grid flex-none place-items-center rounded-full font-semibold ring-1 ring-white/10 ring-inset',
    size === 'lg' ? 'size-11.5 text-xl' : 'size-6.25 text-xs',
    tones[name] || 'bg-info-subtle text-info',
  )}
  title={name || 'Unassigned'}
>
  {name?.[0] || '–'}
</span>
