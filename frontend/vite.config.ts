import adapter from "@sveltejs/adapter-static";
import { sveltekit } from "@sveltejs/kit/vite";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vite";

const target = process.env.TRAKKIN_APP_API_PROXY_TARGET ?? "http://127.0.0.1:8725";
const routes = ["/api", "/callbacks"];

export default defineConfig({
  plugins: [
    tailwindcss(),
    sveltekit({
      adapter: adapter({ fallback: "index.html" }),
      alias: {
        $: "./src",
        $tests: "./tests",
      },
      typescript: {
        config: (config) => {
          config.compilerOptions.paths["$/*"].push("./types/src/*");
          config.include.push("../*.config.ts");
        },
      },
      compilerOptions: {
        runes: ({ filename }) => (filename.split(/[/\\]/).includes("node_modules") ? undefined : true),
      },
      csp: {
        mode: "hash",
        directives: {
          "default-src": ["self"],
          "script-src": ["self"],
          "style-src": ["self", "unsafe-inline"],
          "img-src": ["self", "https:", "data:"],
          "object-src": ["none"],
        },
      },
    }),
  ],
  build: { assetsInlineLimit: 0, license: { fileName: "licenses.txt" } },
  server: { proxy: target ? Object.fromEntries(routes.map((path) => [path, target])) : undefined },
  preview: { host: "0.0.0.0", port: 5173 },
});
