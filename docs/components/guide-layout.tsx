"use client";

import { flattenTree } from "fumadocs-core/page-tree";
import { DocsLayout, type DocsLayoutProps } from "fumadocs-ui/layouts/docs";
import type { LayoutTab } from "fumadocs-ui/layouts/shared";
import { useParams } from "next/navigation";
import { appVersion, guideSections } from "@/lib/site";

export function GuideLayout({ guides, ...props }: DocsLayoutProps & { guides: LayoutTab[] }) {
  const { slug } = useParams<{ slug: string[] }>();
  const version = appVersion(slug[0]);

  // Fumadocs groups folder tabs by parent. These guides span two levels of the tree.
  const tabs = guides.flatMap(({ $folder, ...tab }) => {
    const section = tab.url.split("/")[1];
    if (!$folder || (section !== version && !guideSections.includes(section))) return [];
    return { ...tab, urls: new Set(flattenTree([$folder]).map((page) => page.url)) };
  });

  return <DocsLayout {...props} tabs={tabs} />;
}
