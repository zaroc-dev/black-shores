import { svelte } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';
import { viteSingleFile } from 'vite-plugin-singlefile';
import { defineConfig } from 'vite';
export default defineConfig({
  plugins: [tailwindcss(), svelte({ configFile: false }), viteSingleFile()],
  build: { outDir: '../../.local/demo', emptyOutDir: true, rolldownOptions: { input: 'demo.html' } },
});
