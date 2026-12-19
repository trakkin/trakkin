import { llms, loader } from "fumadocs-core/source";
import { lucideIconsPlugin } from "fumadocs-core/source/plugins/lucide-icons";
import { defineDocs } from "fumadocs-mdx/macro";
import { markdownPath } from "./site";

const docs = defineDocs({ dir: "content/docs" });

export const source = loader({
  baseUrl: "/",
  plugins: [lucideIconsPlugin()],
  source: docs.toFumadocsSource(),
});

export const docsLlms = llms(source, {
  renderPage: async ({ data, url }) =>
    [`# ${data.title} (${url})`, data.description, await data.getText("processed")].filter(Boolean).join("\n\n"),
  renderUrl: ({ url }) => (/^\/.*\.(md|txt)$/.test(url) ? markdownPath(url) : url),
});
