<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import {
  getSource,
  latestScan,
  listItems,
  startScan,
  type ItemResponse,
  type PageResponse,
  type ScanResponse,
} from "$/lib/api/generated/client";
import Button from "$/lib/components/Button.svelte";
import Field from "$/lib/components/Field.svelte";
import Notice from "$/lib/components/Notice.svelte";
import type { PageProps as Props } from "$/routes/catalog/[source]/$types";
import Check from "@lucide/svelte/icons/check";

const POLL_INTERVAL = 1000;

let { params }: Props = $props();

let name = $state("");
let search = $state("");
let items = $state.raw<ItemResponse[]>();
let cursor = $state.raw<string>();
let scan = $state.raw<ScanResponse | null>(null);
let error = $state("");

const scanning = $derived(scan !== null && scan.finishedAt === null);

$effect(() => {
  void run(async () => void (name = (await getSource(params.source)).displayName));
});

$effect(() => {
  const { source } = params;
  const query = { search };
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
        if (scan?.finishedAt) show(await listItems(source, { search }), []);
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

function show(page: PageResponse, previous: ItemResponse[]) {
  items = [...previous, ...page.items];
  cursor = page.nextCursor ?? undefined;
}

const more = () => run(async () => show(await listItems(params.source, { search, cursor }), items ?? []));
const refresh = () => run(async () => void (scan = await startScan(params.source)));
</script>

<svelte:head>
  <title>{name ? `${name} \u00b7 Trakkin` : "Trakkin"}</title>
</svelte:head>

<div class="mb-4 flex flex-wrap items-end justify-between gap-3">
  <div>
    <h1 class="text-xl font-semibold">{name}</h1>
    <p class="text-muted">
      {#if scanning}
        Reading the library&hellip;
      {:else if scan?.finishedAt && !scan.error}
        {scan.itemCount} titles, read {new Date(scan.finishedAt).toLocaleString()}
      {/if}
    </p>
  </div>
  <div class="flex items-end gap-3">
    <Field
      label="Search"
      type="search"
      bind:value={search}
    />
    <Button
      disabled={scanning}
      onclick={refresh}>Read again</Button
    >
  </div>
</div>

{#if error}<Notice>{error}</Notice>{/if}
{#if scan?.error}<Notice>The last read failed: {scan.error}</Notice>{/if}
{#if items}
  <table class="w-full border-collapse text-left">
    <thead class="text-muted">
      <tr class="border-b border-line">
        <th class="py-2 pr-4 font-medium">Title</th>
        <th class="py-2 pr-4 font-medium">References</th>
        <th class="py-2 font-medium">Completed</th>
      </tr>
    </thead>
    <tbody>
      {#each items as item (item.key)}
        <tr class="border-b border-line">
          <td class="py-2 pr-4">{item.title}</td>
          <td class="py-2 pr-4 font-mono text-xs text-muted">{item.references.join(", ")}</td>
          <td class="py-2">
            {#if item.completed}<Check
                size={16}
                aria-label="Completed"
                class="text-accent"
              />{/if}
          </td>
        </tr>
      {:else}
        <tr>
          <td
            colspan="3"
            class="py-6 text-center text-muted">{search ? "Nothing matches this search." : "This library is empty."}</td
          >
        </tr>
      {/each}
    </tbody>
  </table>
  {#if cursor}
    <div class="mt-4 text-center"><Button onclick={more}>Show more</Button></div>
  {/if}
{:else if !error}
  <p class="text-muted">Loading&hellip;</p>
{/if}
