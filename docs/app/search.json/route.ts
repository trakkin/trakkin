import { createFromSource } from "fumadocs-core/search/server";
import { source } from "@/lib/source";

export const revalidate = false;

export const { staticGET: GET } = createFromSource(source, {
  buildIndex: async ({ data, url }) => ({
    id: url,
    url,
    title: data.title,
    description: data.description,
    structuredData: typeof data.structuredData === "function" ? await data.structuredData() : data.structuredData,
  }),
});
