import { getPageTreePeers } from "fumadocs-core/page-tree";
import { llms, loader } from "fumadocs-core/source";
import { lucideIconsPlugin } from "fumadocs-core/source/plugins/lucide-icons";
import { defineDocs } from "fumadocs-mdx/macro";
import { api, operationText, overview } from "./openapi";
import { basePath, developmentVersion, markdownPath } from "./site";

const current = defineDocs({ dir: "content/docs" });
const releases = defineDocs({ dir: ".releases" });

export const source = loader({
  baseUrl: "/",
  plugins: [lucideIconsPlugin()],
  source: {
    current: current.toFumadocsSource({ baseDir: developmentVersion }),
    releases: releases.toFumadocsSource(),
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
    const { data, url, slugs } = page;
    const text = [`# ${data.title} (${basePath}${url})`, data.description];
    if (page.type === "api" || page.type === "overview") {
      text.push(`[OpenAPI specification](${basePath}/openapi/${slugs[0]}.json)`);
      if (page.type === "api") text.push(operationText(page.data));
      else
        text.push(
          apiGroups(url)
            .map((group) => `- [${group.title}](${basePath}${group.url})`)
            .join("\n"),
        );
    } else {
      text.push(await page.data.getText("processed"));
    }
    return text.filter(Boolean).join("\n\n");
  },
  renderUrl: ({ url }) => (/^\/.*\.(md|txt)$/.test(url) ? basePath + markdownPath(url) : url),
  section: (folder) => folder.root === "version" && { collapse: true },
});
