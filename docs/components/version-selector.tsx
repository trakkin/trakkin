"use client";

import Link from "fumadocs-core/link";
import { Popover, PopoverContent, PopoverTrigger } from "fumadocs-ui/components/ui/popover";
import { useTabsGroups } from "fumadocs-ui/contexts/tree";
import type { LayoutTab } from "fumadocs-ui/layouts/shared";
import { ArrowUpRight, Check, ChevronDown, GitBranch, Tag } from "lucide-react";
import { useState } from "react";
import { developmentVersion, repository } from "@/lib/site";

type Props = {
  versions: LayoutTab[];
  latest?: string;
};

export function VersionSelector({ versions, latest }: Props) {
  const [open, setOpen] = useState(false);
  const [group] = useTabsGroups(versions);
  const current = group?.active?.name;
  if (typeof current !== "string") return null;

  const development = current === developmentVersion;
  const githubUrl = `${repository}/${development ? "tree" : "releases/tag"}/${encodeURIComponent(current)}`;
  const githubLabel = development ? "View branch on GitHub" : "View release on GitHub";

  return (
    <div className="flex min-w-0 items-center justify-end px-1">
      <Popover open={open} onOpenChange={setOpen}>
        <PopoverTrigger
          aria-label={`Documentation version: ${current}`}
          className="group inline-flex h-7 min-w-0 max-w-24 items-center gap-1 rounded-md border bg-fd-secondary/50 px-1.5 font-mono text-xs text-fd-muted-foreground transition-colors hover:bg-fd-accent hover:text-fd-foreground focus-visible:outline-fd-ring aria-expanded:bg-fd-accent aria-expanded:text-fd-foreground md:h-6"
        >
          <span className="truncate">{current}</span>
          <ChevronDown className="size-3 shrink-0 transition-transform group-aria-expanded:rotate-180" />
        </PopoverTrigger>
        <PopoverContent
          align="start"
          sideOffset={8}
          aria-label="Documentation version"
          className="w-64 bg-fd-popover p-1"
        >
          <div className="flex items-center justify-between ps-2 pb-1 text-fd-muted-foreground">
            <p className="text-xs font-medium">Documentation version</p>
            <Link
              href={githubUrl}
              aria-label={githubLabel}
              title={githubLabel}
              onClick={() => setOpen(false)}
              className="inline-flex size-8 items-center justify-center rounded-md hover:bg-fd-accent hover:text-fd-foreground focus-visible:outline-fd-ring"
            >
              <ArrowUpRight className="size-4" />
            </Link>
          </div>
          <div className="fd-scroll-container max-h-64 overflow-y-auto">
            {group.options.map(({ title, url }) => {
              const selected = title === current;
              const branch = title === developmentVersion;
              const Icon = branch ? GitBranch : Tag;
              const label = branch ? "Development" : title === latest ? "Latest" : undefined;

              return (
                <Link
                  key={url}
                  href={url}
                  aria-current={selected ? "page" : undefined}
                  onClick={() => setOpen(false)}
                  className="flex items-center gap-2 rounded-lg px-2 py-2 hover:bg-fd-accent aria-[current=page]:bg-fd-primary/10"
                >
                  <Icon className="size-4 shrink-0 text-fd-muted-foreground" />
                  <span className="flex-1 font-mono text-xs wrap-anywhere">{title}</span>
                  {label && <span className="text-xs text-fd-muted-foreground">{label}</span>}
                  {selected && <Check className="size-4 shrink-0 text-fd-primary" />}
                </Link>
              );
            })}
          </div>
        </PopoverContent>
      </Popover>
    </div>
  );
}
