import { readdirSync } from "node:fs";
import { basename } from "node:path";
import type { MetaData, StaticSource } from "fumadocs-core/source";
import { createOpenAPI, type OpenAPIPageData } from "fumadocs-openapi/server";
import { apiContentDir } from "./site";

const input = Object.fromEntries(
  readdirSync("public/openapi")
    .filter((file) => file.endsWith(".json"))
    .map((file) => [basename(file, ".json"), `public/openapi/${file}`]),
);

const openapi = createOpenAPI({ input });
const schemas = await openapi.getSchemas();

for (const { bundled } of Object.values(schemas)) {
  for (const path of Object.values(bundled.paths ?? {})) {
    for (const operation of Object.values(path ?? {})) {
      if (typeof operation !== "object" || !("operationId" in operation)) continue;
      if (typeof operation.operationId !== "string" || operation.summary) continue;
      const label = operation.operationId.replaceAll("_", " ");
      operation.summary = label.charAt(0).toUpperCase() + label.slice(1);
    }
  }
}

export const api = await openapi.staticSource({
  per: "tag",
  name: ({ schemaId, tag }) => `${schemaId}/${apiContentDir}/${tag?.name ?? "unknown"}`,
});

interface OverviewData {
  title: string;
  description?: string;
  full: false;
  structuredData: OpenAPIPageData["structuredData"];
}

export const overview: StaticSource<{ pageData: OverviewData; metaData: MetaData }> = {
  files: Object.entries(schemas).map(([version, { bundled }]) => ({
    type: "page",
    path: `${version}/${apiContentDir}/index.mdx`,
    data: {
      title: "API Overview",
      description: bundled.info?.description || undefined,
      full: false,
      structuredData: { headings: [], contents: [] },
    },
  })),
};

export function operationText(data: OpenAPIPageData) {
  const { bundled } = data.getSchema();
  const { operations = [] } = data.getOpenAPIPageProps();
  return operations
    .map(({ method, path }) => {
      const operation = bundled.paths?.[path]?.[method];
      return [`## ${method.toUpperCase()} ${path}`, operation?.summary, operation?.description]
        .filter(Boolean)
        .join("\n\n");
    })
    .join("\n\n");
}
