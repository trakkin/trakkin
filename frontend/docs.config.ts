import { defineConfig } from "@playwright/test";
import browsers from "./playwright.config.ts";

export default defineConfig({
  testDir: "./tests/docs",
  reporter: "line",
  timeout: 60_000,
  webServer: browsers.webServer,
  use: {
    baseURL: browsers.use?.baseURL,
    viewport: { width: 1280, height: 840 },
    colorScheme: "dark",
    reducedMotion: "reduce",
    locale: "en-US",
    timezoneId: "UTC",
  },
});
