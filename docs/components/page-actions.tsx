"use client";

import { MarkdownCopyButton, ViewOptionsPopover } from "fumadocs-ui/layouts/docs/page";
import { githubFileUrl, markdownPath } from "@/lib/site";

export function PageActions({ url, path }: { url: string; path?: string }) {
  const markdownUrl = markdownPath(`${url === "/" ? "/index" : url}.md`);
  const pageUrl = typeof window === "undefined" ? undefined : `${window.location.origin}${url}/`;

  return (
    <div className="flex flex-wrap items-center gap-2 border-b pb-6">
      <MarkdownCopyButton markdownUrl={markdownUrl} />
      <ViewOptionsPopover pageUrl={pageUrl} markdownUrl={markdownUrl} githubUrl={path && githubFileUrl(path)} />
    </div>
  );
}
