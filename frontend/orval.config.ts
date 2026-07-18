import { defineConfig } from "orval";

export default defineConfig({
  api: {
    hooks: { afterAllFilesWrite: "oxfmt" },
    input: "../target/openapi/trakkin.openapi.json",
    output: {
      client: "fetch",
      mode: "single",
      override: {
        header: false,
        jsDoc: { filter: () => [] },
        mutator: { path: "./src/lib/api/client.ts", name: "generatedFetch" },
        fetch: { includeHttpResponseReturnType: false },
      },
      target: process.env.TRAKKIN_APP_API_GENERATION_TARGET ?? "./src/lib/api/generated/client.ts",
      urlEncodeParameters: true,
    },
  },
});
