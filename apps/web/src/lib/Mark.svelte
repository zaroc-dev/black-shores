<script lang="ts">
  import {
    PanelsTopLeft,
    FileText,
    Box,
    BookOpen,
    Power,
    GitPullRequest,
    WandSparkles,
  } from '@lucide/svelte';
  let { kind }: { kind: string } = $props();
  const types: Record<string, [typeof Box, string]> = {
    App: [PanelsTopLeft, 'bg-info-subtle text-info'],
    Report: [FileText, 'bg-violet-subtle text-violet'],
    Model: [Box, 'bg-warning-subtle text-warning'],
    Note: [BookOpen, 'bg-success-subtle text-success'],
    'LAB-4': [Power, 'bg-warning-subtle text-warning'],
    'WEB-14': [GitPullRequest, 'bg-success-subtle text-success'],
    skill: [WandSparkles, 'bg-violet-subtle text-violet'],
  };
  const spec = $derived(types[kind] || types.Note);
  const Icon = $derived(spec[0]);
</script>

<span class={'inline-grid size-9 flex-none place-items-center rounded-[10px] ' + spec[1]}>
  <Icon class="size-4.5" />
</span>
