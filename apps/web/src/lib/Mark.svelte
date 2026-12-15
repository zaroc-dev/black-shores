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
    App: [PanelsTopLeft, 'blue'],
    Report: [FileText, 'violet'],
    Model: [Box, 'gold'],
    Note: [BookOpen, 'green'],
    'LAB-4': [Power, 'gold'],
    'WEB-14': [GitPullRequest, 'green'],
    skill: [WandSparkles, 'violet'],
  };
  const spec = $derived(types[kind] || types.Note);
  const Icon = $derived(spec[0]);
</script>

<span class={'mark ' + spec[1]}><Icon size={18} /></span>
