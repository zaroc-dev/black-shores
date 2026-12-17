<script lang="ts">
  import type { HTMLSelectAttributes } from 'svelte/elements';
  import ChevronDownIcon from '@lucide/svelte/icons/chevron-down';
  import { nativeSelectClass } from '#lib/components/ui/native-select/native-select.svelte';
  import { cn } from '#lib/utils.ts';

  // A one-way native select styled like NativeSelect. It always shows `value`, the stored state,
  // so a change the server refuses or has not confirmed yet never sticks in the control.
  let { value, class: className, children, ...rest }: HTMLSelectAttributes = $props();
</script>

<div
  class={cn('group/native-select relative w-fit has-[select:disabled]:opacity-50', className)}
  data-slot="native-select-wrapper"
>
  <select {value} data-slot="native-select" class={nativeSelectClass} {...rest}>
    {@render children?.()}
  </select>
  <ChevronDownIcon
    class="pointer-events-none absolute top-1/2 right-2.5 size-4 -translate-y-1/2 text-muted-foreground select-none"
    aria-hidden="true"
  />
</div>
