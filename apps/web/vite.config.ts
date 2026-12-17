import { realpathSync } from 'node:fs';
import { createRequire } from 'node:module';
import { dirname, resolve } from 'node:path';
import adapter from '@sveltejs/adapter-static';
import tailwindcss from '@tailwindcss/vite';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig } from 'vite';

function sharedNodeModulesDir(): string {
  const req = createRequire(resolve(process.cwd(), 'package.json'));
  return dirname(dirname(realpathSync(req.resolve('vite/package.json'))));
}

function apiProxyTarget(raw: string | undefined): string {
  if (raw === undefined) return 'http://127.0.0.1:3210';

  const ipv4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3}):(\d{1,5})$/.exec(raw);
  if (ipv4) {
    const octets = ipv4.slice(1, 5);
    const portStr = ipv4[5];
    const validOctets = octets.every((o) => /^(?:0|[1-9]\d{0,2})$/.test(o) && Number(o) <= 255);
    const validPort = /^[1-9]\d{0,4}$/.test(portStr) && Number(portStr) <= 65535;
    if (validOctets && octets[0] === '127' && validPort) {
      return `http://${octets.join('.')}:${portStr}`;
    }
    throw new Error(`BS_ADDR must be a loopback address with port 1-65535: ${raw}`);
  }

  const ipv6 = /^\[([0-9a-fA-F:]+)\]:(\d{1,5})$/.exec(raw);
  if (ipv6) {
    const [, host, portStr] = ipv6;
    const validPort = /^[1-9]\d{0,4}$/.test(portStr) && Number(portStr) <= 65535;
    if (validPort) {
      try {
        const parsed = new URL(`http://[${host}]:${portStr}`);
        if (parsed.hostname === '[::1]') {
          return `http://[::1]:${portStr}`;
        }
      } catch {
        // Fall through to error below.
      }
    }
  }

  throw new Error(`BS_ADDR must be a loopback address with port 1-65535: ${raw}`);
}

export default defineConfig({
  plugins: [tailwindcss(), sveltekit({ adapter: adapter() })],
  server: {
    fs: { allow: [sharedNodeModulesDir()] },
    proxy: { '/api': apiProxyTarget(process.env.BS_ADDR) },
  },
});
