<script lang="ts">
  let { name }: { name: string } = $props();
  const tones: Record<string, string> = {
    Mira: 'violet',
    Kaito: 'green',
    Echo: 'gold',
    Iris: 'rose',
    Pico: 'blue',
  };
</script>

<span class={'avatar ' + (tones[name] || 'blue')} title={name || 'Unassigned'}>{name?.[0] || '–'}</span>
