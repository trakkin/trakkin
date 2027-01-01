import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: "./tests/e2e",
  fullyParallel: true,
  forbidOnly: true,
  outputDir: "test-results",
  retries: 0,
  reporter: "line",
  timeout: 60_000,
  globalTimeout: 600_000,
  use: {
    baseURL: "http://127.0.0.1:4173",
  },
  webServer: {
    command: "pnpm start --host 127.0.0.1 --port 4173 --strictPort",
    env: { TRAKKIN_APP_PUBLIC_URL: "http://127.0.0.1:4173", TRAKKIN_APP_API_PROXY_TARGET: "" },
    url: "http://127.0.0.1:4173",
    timeout: 120_000,
    reuseExistingServer: false,
  },
  // Behavior rarely differs between browsers, so tests run in Firefox and on a phone only if they are tagged.
  projects: [
    {
      name: "desktop",
      use: { ...devices["Desktop Chrome"], viewport: { width: 1440, height: 960 } },
    },
    {
      name: "firefox",
      grep: /@firefox/,
      use: { ...devices["Desktop Firefox"], viewport: { width: 1440, height: 960 } },
    },
    {
      name: "mobile",
      grep: /@mobile/,
      use: devices["Pixel 10"],
    },
  ],
});
