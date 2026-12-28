<script lang="ts">
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import ArrowDownUp from "@lucide/svelte/icons/arrow-down-up";
import ArrowRight from "@lucide/svelte/icons/arrow-right";
import Cable from "@lucide/svelte/icons/cable";
import CirclePlus from "@lucide/svelte/icons/circle-plus";
import CornerDownLeft from "@lucide/svelte/icons/corner-down-left";
import File from "@lucide/svelte/icons/file";
import Folder from "@lucide/svelte/icons/folder";
import GitBranch from "@lucide/svelte/icons/git-branch";
import History from "@lucide/svelte/icons/history";
import ListChecks from "@lucide/svelte/icons/list-checks";
import ListTodo from "@lucide/svelte/icons/list-todo";
import Package from "@lucide/svelte/icons/package";
import Search from "@lucide/svelte/icons/search";
import SearchX from "@lucide/svelte/icons/search-x";
import Server from "@lucide/svelte/icons/server";
import ShieldCheck from "@lucide/svelte/icons/shield-check";
import X from "@lucide/svelte/icons/x";
import {
  Button,
  Dialog,
  EmptyState,
  IconButton,
  MediaArtwork,
  Notice,
  Spinner,
  type ArtworkImage,
  type NavigationItem,
} from "@trakkin/svelte";
import { joined } from "@trakkin/svelte/format";
import { Command } from "bits-ui";
import { tick } from "svelte";
import { catalogHref } from "#/lib/api/catalog.ts";
import { getCatalog } from "#/lib/api/generated/client.ts";
import { mappingHref } from "#/lib/api/mappings.ts";
import { loadSourceDirectory, type SourceDirectoryEntry } from "#/lib/api/source-directory.ts";
import { accessIssue, administration, navigation } from "#/lib/components/layout/navigation.ts";
import { artworkImages, iconImages } from "#/lib/presentation/artwork.ts";
import { session } from "#/lib/state/session.ts";

type Props = { open: boolean };

type Destination = NavigationItem & { detail?: string; keywords?: string; images?: ArtworkImage[] };

let { open = $bindable() }: Props = $props();

const actions: Destination[] = [
  {
    label: "New connection",
    href: resolve("integrations/connections?create=1"),
    icon: CirclePlus,
    keywords: "add create account",
  },
  {
    label: "Add provider source",
    href: resolve("integrations/sources?add=1"),
    icon: CirclePlus,
    keywords: "trust repository",
  },
  { label: "New mapping", href: resolve("mappings?create=1"), icon: CirclePlus, keywords: "add create edit import" },
  {
    label: "Add mapping source",
    href: resolve("mappings/sources?create=1"),
    icon: CirclePlus,
    keywords: "git repository",
  },
  { label: "Create policy", href: resolve("synchronization?create=1"), icon: CirclePlus, keywords: "new sync rule" },
];
const views: Destination[] = [
  ...administration.slice(1),
  { label: "Connections", href: resolve("integrations/connections"), icon: Cable },
  { label: "Providers", href: resolve("integrations/providers"), icon: Package, keywords: "install releases" },
  { label: "Provider sources", href: resolve("integrations/sources"), icon: ShieldCheck },
  { label: "Mapping sources", href: resolve("mappings/sources"), icon: GitBranch },
  { label: "Local mappings", href: mappingHref({ source: "local" }), icon: Folder },
  { label: "Run history", href: resolve("synchronization?tab=runs"), icon: History, keywords: "synchronization" },
  {
    label: "Runs awaiting review",
    href: resolve("synchronization?tab=runs&status=awaiting_review"),
    icon: ListTodo,
    keywords: "pending approval synchronization",
  },
  { label: "Findings", href: resolve("synchronization?tab=findings"), icon: ListChecks, keywords: "synchronization" },
];
let query = $state("");
let sources = $state.raw<SourceDirectoryEntry[]>([]);
let results = $state.raw<Destination[]>([]);
let revision = $state(0);
let loading = $state(false);
let searching = $state(false);
let directoryFailed = $state(false);
let searchFailed = $state(false);
let input = $state<HTMLInputElement | null>(null);
let opener: HTMLElement | undefined;
const search = $derived(query.trim());
const libraries = $derived.by(() => {
  const items: Destination[] = [];
  const seen = new Set<string>();
  for (const { connection, source, providerName } of sources) {
    if (!seen.has(connection.id)) {
      seen.add(connection.id);
      items.push({
        label: connection.displayName,
        detail: providerName,
        icon: Server,
        images: iconImages(connection.icon, connection.providerIcon),
        href: catalogHref(connection.id),
      });
    }
    items.push({
      label: source.displayName,
      detail: joined(connection.displayName, source.accountDisplayName),
      images: iconImages(source.icon),
      icon: Folder,
      href: catalogHref(connection.id, source.id),
    });
  }
  return items;
});
const groups = $derived.by<{ label: string; items: Destination[] }[]>(() => {
  const words = search.toLowerCase().split(/\s+/);
  const matches = (item: Destination) => {
    if (accessIssue(item.href, $session)) return false;
    const text = [item.label, item.detail, item.keywords].join(" ").toLowerCase();
    return words.every((word) => text.includes(word));
  };
  return [
    { label: "Pages", items: navigation.filter(matches) },
    { label: "Actions", items: actions.filter(matches) },
    { label: "Views", items: views.filter(matches) },
    { label: "Libraries", items: libraries.filter(matches) },
    { label: "Catalog", items: results },
  ].filter((group) => group.items.length);
});

$effect(() => {
  if (!open) return;
  opener = document.activeElement instanceof HTMLElement ? document.activeElement : undefined;
  query = "";
});

$effect(() => {
  if (!open) return;
  void revision;
  loading = true;
  sources = [];
  directoryFailed = false;
  const controller = new AbortController();
  void loadSourceDirectory(controller.signal)
    .then((directory) => {
      if (!controller.signal.aborted) sources = directory.sources;
    })
    .catch(() => {
      if (!controller.signal.aborted) directoryFailed = true;
    })
    .finally(() => {
      if (!controller.signal.aborted) loading = false;
    });
  return () => controller.abort();
});

$effect(() => {
  results = [];
  searching = false;
  searchFailed = false;
  if (!open || search.length < 2) return;
  const text = search;
  const queue = sources.filter(({ source }) => source.availability === "available");
  if (!queue.length) return;
  const controller = new AbortController();
  const { signal } = controller;
  searching = true;
  const timer = setTimeout(async () => {
    const hits = new Map<string, Destination>();
    async function searchLibraries() {
      while (!signal.aborted && queue.length && hits.size < 12) {
        const entry = queue.shift();
        if (!entry) break;
        const { source, connection } = entry;
        const page = await getCatalog(source.id, { search: text, descendants: true, limit: 5 }, { signal }).catch(
          () => {
            if (!signal.aborted) searchFailed = true;
            return null;
          },
        );
        if (signal.aborted) return;
        for (const { item, ancestors } of page?.entries ?? []) {
          const href = catalogHref(connection.id, source.id, item.key);
          hits.set(href, {
            label: item.title || item.key,
            icon: File,
            images: artworkImages(item.artwork, "square"),
            detail: joined(ancestors.map(({ title }) => title).join(" / "), source.displayName, connection.displayName),
            href,
          });
        }
        results = [...hits.values()].slice(0, 12);
      }
    }
    await Promise.all(Array.from({ length: 3 }, searchLibraries));
    if (!signal.aborted) searching = false;
  }, 300);
  return () => {
    clearTimeout(timer);
    controller.abort();
  };
});

async function select(href: string) {
  opener = undefined;
  open = false;
  await tick();
  await goto(href);
}
</script>

<Dialog.Root bind:open>
  <Dialog.Content
    size="lg"
    onOpenAutoFocus={(event) => {
      event.preventDefault();
      input?.focus();
    }}
    onCloseAutoFocus={(event) => {
      event.preventDefault();
      opener?.focus();
    }}
  >
    <Dialog.Title class="sr-only">Quick jump</Dialog.Title>
    <Dialog.Description class="sr-only">Search pages, actions, libraries and catalog titles.</Dialog.Description>
    <Command.Root
      loop
      shouldFilter={false}
      label="Quick jump"
      class="flex min-h-0 flex-col"
    >
      <div class="flex shrink-0 items-center gap-3 border-b border-border-subtle px-4 py-3">
        <Search
          size={17}
          aria-hidden="true"
          class="text-text-muted"
        />
        <Command.Input
          bind:ref={input}
          bind:value={query}
          class="min-w-0 flex-1 bg-transparent text-body outline-none! placeholder:text-text-muted"
          placeholder="Search this workspace&hellip;"
        />
        {#if loading || searching}<Spinner size={14} />{/if}
        <IconButton
          size="sm"
          label="Close quick jump"
          onclick={() => (open = false)}
        >
          <X size={15} />
        </IconButton>
      </div>
      <Command.List class="h-[min(24rem,55dvh)] min-h-0 overflow-y-auto p-2">
        <Command.Viewport>
          {#each groups as group (group.label)}
            <Command.Group value={group.label}>
              <Command.GroupHeading class="px-2 pt-3 pb-1.5 text-meta font-medium text-text-muted">
                {group.label}
              </Command.GroupHeading>
              <Command.GroupItems>
                {#each group.items as item (item.href)}
                  <Command.Item
                    value={item.href}
                    title={item.detail ? `${item.label} \u00b7 ${item.detail}` : item.label}
                    onSelect={() => void select(item.href)}
                    class="group flex cursor-pointer items-center gap-2.5 rounded-control px-2.5 py-2 text-label text-text-secondary outline-none data-selected:bg-accent/8 data-selected:text-accent"
                  >
                    {#if item.images}
                      <MediaArtwork
                        images={item.images}
                        shape="square"
                        frame="thumbnail"
                        class="size-8 shrink-0"
                      >
                        {#snippet placeholder()}
                          <item.icon
                            size={15}
                            aria-hidden="true"
                            class="text-text-muted"
                          />
                        {/snippet}
                      </MediaArtwork>
                    {:else}
                      <item.icon
                        size={15}
                        aria-hidden="true"
                        class="shrink-0"
                      />
                    {/if}
                    <span class="min-w-0 flex-1">
                      <span class="block truncate">{item.label}</span>
                      {#if item.detail}
                        <span class="block truncate text-meta text-text-muted">{item.detail}</span>
                      {/if}
                    </span>
                    <ArrowRight
                      size={14}
                      class="shrink-0 opacity-0 group-data-selected:opacity-100"
                      aria-hidden="true"
                    />
                  </Command.Item>
                {/each}
              </Command.GroupItems>
            </Command.Group>
          {:else}
            {#if loading || searching}<p
                class="p-6 text-center text-label text-text-muted"
                role="status"
              >
                Searching libraries&hellip;
              </p>
            {:else if !directoryFailed && !searchFailed}<EmptyState
                icon={SearchX}
                title="No results"
                description="Try a shorter search or check the spelling."
              />{/if}
          {/each}
        </Command.Viewport>
      </Command.List>
      {#if directoryFailed || searchFailed}
        <Notice
          tone="warning"
          class="mx-2 mb-2"
        >
          {directoryFailed ? "Libraries could not be loaded." : "Some libraries could not be searched."}
          {#snippet actions()}
            <Button
              size="sm"
              variant="ghost"
              onclick={() => {
                revision++;
                input?.focus();
              }}
            >
              Retry
            </Button>
          {/snippet}
        </Notice>
      {/if}
      <div
        aria-hidden="true"
        class="flex shrink-0 items-center gap-2 border-t border-border-subtle bg-white/2 px-4 py-2.5 text-meta text-text-muted"
      >
        <ArrowDownUp size={12} /> Navigate <CornerDownLeft
          class="ml-2"
          size={12}
        /> Open <span class="ml-auto">Esc to close</span>
      </div>
    </Command.Root>
  </Dialog.Content>
</Dialog.Root>
