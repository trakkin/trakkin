import { createFromSource } from "fumadocs-core/search/server";
import { source } from "@/lib/source";

export const revalidate = false;

export const { staticGET: GET } = createFromSource(source, {
  buildIndex: async ({ data, slugs, url }) => ({
    id: url,
    url,
    tag: slugs[0],
    title: data.title,
    description: data.description,
    structuredData: typeof data.structuredData === "function" ? await data.structuredData() : data.structuredData,
  }),
});
