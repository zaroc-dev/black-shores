import { defineConfig } from '@playwright/test';

export default defineConfig({
  testDir: 'tests',
  timeout: 15000,
  expect: { timeout: 3500 },
  use: {
    launchOptions: { executablePath: process.env.CHROME_BIN },
    viewport: { width: 1440, height: 900 },
    actionTimeout: 3500,
  },
  projects: [
    { name: 'kit', testMatch: /prototype\.spec\.ts/ },
    { name: 'standalone', testMatch: /prototype\.spec\.ts/ },
    { name: 'api', testMatch: /slice1\.spec\.ts/, timeout: 60000 },
  ],
});
