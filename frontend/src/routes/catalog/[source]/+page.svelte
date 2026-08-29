<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import {
  getItem,
  getSource,
  latestScan,
  listItems,
  startScan,
  type EntryResponse,
  type ItemDetailResponse,
  type PageResponse,
  type ScanResponse,
} from "$/lib/api/generated/client";
import { isCompleted } from "$/lib/fields";
import type { PageProps as Props } from "$/routes/catalog/[source]/$types";
import { resolve } from "$app/paths";
import { page } from "$app/state";
import { Check, Library } from "@lucide/svelte";
import { Button, EmptyState, LoadingState, NoResults, Notice, PageFrame, SearchToolbar } from "@trakkin/svelte";

const POLL_INTERVAL = 1000;

let { params }: Props = $props();

let name = $state("");
let search = $state("");
let item = $state.raw<ItemDetailResponse>();
let items = $state.raw<EntryResponse[]>();
let cursor = $state.raw<string>();
let scan = $state.raw<ScanResponse | null>(null);
let error = $state("");

const parent = $derived(page.url.searchParams.get("item") ?? undefined);
const scanning = $derived(scan !== null && scan.finishedAt === null);

$effect(() => {
  void run(async () => void (name = (await getSource(params.source)).displayName));
});

$effect(() => {
  const { source } = params;
  const key = parent;
  search = "";
  void run(async () => void (item = key === undefined ? undefined : await getItem(source, key)));
});

$effect(() => {
  const { source } = params;
  const query = { parent, search };
  const controller = new AbortController();
  const timer = setTimeout(
    () => run(async () => show(await listItems(source, query, { signal: controller.signal }), []), controller.signal),
    search ? 200 : 0,
  );
  return () => {
    clearTimeout(timer);
    controller.abort();
  };
});

$effect(() => {
  void run(async () => void (scan = await latestScan(params.source)));
});

$effect(() => {
  if (!scanning) return;
  const { source } = params;
  const timer = setInterval(
    () =>
      run(async () => {
        scan = await latestScan(source);
        if (scan?.finishedAt) show(await listItems(source, { parent, search }), []);
      }),
    POLL_INTERVAL,
  );
  return () => clearInterval(timer);
});

async function run(action: () => Promise<void>, signal?: AbortSignal) {
  try {
    await action();
    error = "";
  } catch (cause) {
    if (signal?.aborted) return;
    error = getErrorMessage(cause, "The library could not be loaded");
  }
}

function show(next: PageResponse, previous: EntryResponse[]) {
  items = [...previous, ...next.items];
  cursor = next.nextCursor ?? undefined;
}

function link(key?: string) {
  const path = resolve("/catalog/[source]", { source: params.source });
  return key === undefined ? path : `${path}?${new URLSearchParams({ item: key })}`;
}

const more = () => run(async () => show(await listItems(params.source, { parent, search, cursor }), items ?? []));
const refresh = () => run(async () => void (scan = await startScan(params.source)));
</script>

<PageFrame
  title={item?.title ?? name}
  documentTitle={name}
  refresh={{ label: "Read the library again", busy: scanning, onclick: refresh }}
>
  <SearchToolbar
    label="Items"
    searchLabel="Search titles"
    bind:value={search}
  >
    {#snippet before()}
      {#if item}
        <nav
          aria-label="Path"
          class="flex gap-2 text-label text-text-muted"
        >
          <a
            href={link()}
            class="hover:text-text-primary">{name}</a
          >
          {#each item.ancestors as ancestor (ancestor.key)}
            <span aria-hidden="true">/</span>
            <a
              href={link(ancestor.key)}
              class="hover:text-text-primary">{ancestor.title}</a
            >
          {/each}
        </nav>
      {/if}
    {/snippet}
    {#snippet actions()}
      <span class="text-meta text-text-muted">
        {#if scanning}
          Reading the library, {scan?.itemCount} items so far&hellip;
        {:else if scan?.finishedAt && !scan.error}
          {item ? "Read" : `${scan.itemCount} items, read`} {new Date(scan.finishedAt).toLocaleString()}
        {/if}
      </span>
    {/snippet}
  </SearchToolbar>

  {#if error}<Notice banner>{error}</Notice>{/if}
  {#if scan?.error}<Notice banner>The last read failed: {scan.error}</Notice>{/if}
  {#if items?.length}
    <div class="page-gutter min-h-0 flex-1 overflow-y-auto py-2">
      <table class="w-full border-collapse text-left text-label">
        <thead class="text-text-muted">
          <tr class="border-b border-border-subtle">
            <th class="py-2 pr-4 font-medium">Title</th>
            <th class="py-2 pr-4 font-medium">Addresses</th>
            <th class="py-2 font-medium">State</th>
          </tr>
        </thead>
        <tbody>
          {#each items as item (item.key)}
            <tr class="border-b border-border-subtle">
              <td class="py-2 pr-4">
                {#if item.children}<a
                    href={link(item.key)}
                    class="hover:text-accent">{item.title}</a
                  >{:else}{item.title}{/if}
              </td>
              <td class="py-2 pr-4 font-mono text-meta text-text-muted">{item.addresses.join(", ")}</td>
              <td class="py-2">
                {#each item.fields as { field, value }, index (index)}
                  {#if field.kind === "progress"}
                    {@const extent = item.extents.find(({ axis }) => axis === field.axis)}
                    <span class="text-text-muted">{value.value}{extent ? ` / ${extent.count}` : ""}</span>
                  {/if}
                {/each}
                {#if isCompleted(item)}<Check
                    size={16}
                    aria-label="Completed"
                    class="inline text-accent"
                  />{/if}
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
      {#if cursor}
        <div class="mt-4 text-center"><Button onclick={more}>Show more</Button></div>
      {/if}
    </div>
  {:else if items && search}
    <NoResults
      fill
      title="Nothing matches this search"
      clearLabel="Clear search"
      onclear={() => (search = "")}
    />
  {:else if items}
    <EmptyState
      fill
      icon={Library}
      title="There is nothing here"
    />
  {:else if !error}
    <LoadingState />
  {/if}
</PageFrame>
