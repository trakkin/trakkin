"use client";

import { MarkdownCopyButton, ViewOptionsPopover } from "fumadocs-ui/layouts/docs/page";
import { basePath, markdownPath } from "@/lib/site";

export function PageActions({ url, githubUrl }: { url: string; githubUrl?: string }) {
  const markdownUrl = markdownPath(`${url}.md`);
  const pageUrl = typeof window === "undefined" ? undefined : `${window.location.origin}${basePath}${url}/`;

  return (
    <div className="flex flex-wrap items-center gap-2 border-b pb-6">
      <MarkdownCopyButton markdownUrl={markdownUrl} />
      <ViewOptionsPopover pageUrl={pageUrl} markdownUrl={markdownUrl} githubUrl={githubUrl} />
    </div>
  );
}
