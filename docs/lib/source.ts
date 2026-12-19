import { getPageTreePeers } from "fumadocs-core/page-tree";
import { llms, loader } from "fumadocs-core/source";
import { lucideIconsPlugin } from "fumadocs-core/source/plugins/lucide-icons";
import { defineDocs } from "fumadocs-mdx/macro";
import { api, operationText, overview } from "./openapi";
import { markdownPath } from "./site";

const docs = defineDocs({ dir: "content/docs" });

export const source = loader({
  baseUrl: "/",
  plugins: [lucideIconsPlugin()],
  source: {
    docs: docs.toFumadocsSource(),
    api,
    overview,
  },
});

export function apiGroups(url: string) {
  return getPageTreePeers(source.getPageTree(), url).map((node) => ({
    url: node.url,
    title: source.getNodePage(node)?.data.title ?? node.url,
  }));
}

export const docsLlms = llms(source, {
  renderPage: async (page) => {
    const { data, url } = page;
    const text = [`# ${data.title} (${url})`, data.description];
    if (page.type === "api" || page.type === "overview") {
      text.push(`[OpenAPI specification](/openapi.json)`);
      if (page.type === "api") text.push(operationText(page.data));
      else
        text.push(
          apiGroups(url)
            .map((group) => `- [${group.title}](${group.url})`)
            .join("\n"),
        );
    } else {
      text.push(await page.data.getText("processed"));
    }
    return text.filter(Boolean).join("\n\n");
  },
  renderUrl: ({ url }) => (/^\/.*\.(md|txt)$/.test(url) ? markdownPath(url) : url),
});
