<script lang="ts" generics="T extends string | boolean">
  import { cn } from '#lib/utils.ts';

  // An underlined tab strip. Each tab is a plain button that switches a view in place.
  let {
    items,
    active,
    label = (item: T) => String(item),
    onselect,
    class: className,
  }: {
    items: readonly T[];
    active: T;
    label?: (item: T) => string;
    onselect: (item: T) => void;
    class?: string;
  } = $props();
</script>

<div class={cn('tabs my-4 flex gap-5 overflow-x-auto border-b border-border', className)}>
  {#each items as item}
    <button
      type="button"
      class={cn(
        '-mb-px flex-none cursor-pointer border-b-2 border-transparent px-0.5 py-2.5 text-[13px] font-medium text-muted-foreground transition-colors hover:text-foreground',
        item === active && 'active border-primary text-foreground',
      )}
      aria-current={item === active ? 'true' : undefined}
      onclick={() => onselect(item)}
    >
      {label(item)}
    </button>
  {/each}
</div>
