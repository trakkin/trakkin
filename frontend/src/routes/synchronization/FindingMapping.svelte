<script lang="ts">
import Search from "@lucide/svelte/icons/search";
import { Button, Notice, Select, TextInput } from "@trakkin/svelte";
import { onDestroy, untrack } from "svelte";
import { itemReferences } from "#/lib/api/catalog.ts";
import { getErrorMessage } from "#/lib/api/client.ts";
import { getCatalog, mappingState, saveMapping, type Item } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import type { SourceDirectory } from "#/lib/api/source-directory.ts";
import { isSimpleReference } from "#/lib/presentation/synchronization.ts";
import { sessionRequest } from "#/lib/state/session.ts";

type Props = {
  reference: string;
  sourceId?: string | null;
  title?: string | null;
  destinations?: string[];
  directory: SourceDirectory;
  onclose: () => void;
};

let { reference, sourceId, title, destinations, directory, onclose }: Props = $props();

const choices = $derived(
  directory.sources.filter(
    ({ source }) => source.id !== sourceId && (!destinations || destinations.includes(source.id)),
  ),
);
let library = $state(untrack(() => choices[0]?.source.id ?? ""));
let query = $state(untrack(() => title ?? ""));
let entries = $state<{ item: Item; references: string[] }[]>();
let targetKey = $state("");
let targetReference = $state("");
let searching = $state(false);
let saving = $state(false);
let saved = $state(false);
let error = $state("");
const request = latestRequest();
const scope = sessionRequest().signal;
onDestroy(request.cancel);
const target = $derived(entries?.find(({ item }) => item.key === targetKey));
const id = $props.id();

function invalidate() {
  request.cancel();
  entries = undefined;
  targetKey = "";
  targetReference = "";
  searching = false;
  error = "";
}

async function search() {
  if (!query.trim() || !library || saving) return;
  invalidate();
  const signal = request.start(scope);
  searching = true;
  try {
    const result = await getCatalog(library, { search: query.trim(), descendants: true, limit: 16 }, { signal });
    if (!signal.aborted)
      entries = result.entries.flatMap(({ item }) => {
        const references = itemReferences(item).filter(
          (candidate) => candidate !== reference && isSimpleReference(candidate),
        );
        return references.length ? [{ item, references }] : [];
      });
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Could not search the library.");
  } finally {
    if (!signal.aborted) searching = false;
  }
}

function select(key: string) {
  targetKey = key;
  targetReference = entries?.find(({ item }) => item.key === key)?.references[0] ?? "";
  error = "";
}

async function save() {
  if (
    !isSimpleReference(reference) ||
    !isSimpleReference(targetReference) ||
    targetReference === reference ||
    saving ||
    saved
  )
    return;
  const signal = request.start(scope);
  saving = true;
  error = "";
  try {
    const { fingerprint } = await mappingState({ signal });
    await saveMapping({ expectedFingerprint: fingerprint, record: `${reference} <=> ${targetReference}` }, { signal });
    if (!signal.aborted) saved = true;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Could not save the mapping.");
  } finally {
    if (!signal.aborted) saving = false;
  }
}
</script>

<section
  class="space-y-3 border-l-2 border-accent/30 py-2 pl-3 sm:pl-4"
  aria-label="Create item mapping"
>
  <div class="flex flex-wrap items-start justify-between gap-2">
    <div class="min-w-0">
      <h4 class="wrap-anywhere text-label font-medium">Map {title || "source item"}</h4>
      <p class="wrap-anywhere font-mono text-meta text-text-muted">{reference}</p>
    </div>
    <Button
      size="sm"
      variant="ghost"
      disabled={saving}
      onclick={onclose}
    >
      {saved ? "Done" : "Cancel"}
    </Button>
  </div>
  {#if saved}
    <p
      role="status"
      class="text-label text-success"
    >
      Mapping saved. Preview the policy again to check the match.
    </p>
  {:else if choices.length}
    <form
      class="flex flex-wrap items-start gap-3"
      onsubmit={(event) => {
        event.preventDefault();
        void search();
      }}
    >
      <div class="min-w-0 flex-[1_1_12rem] space-y-1">
        <p class="text-meta text-text-muted">Destination library</p>
        <Select
          ariaLabel="Destination library"
          value={library}
          disabled={saving}
          items={choices.map(({ source, connection }) => ({
            value: source.id,
            label: source.displayName,
            description: connection.displayName,
          }))}
          onValueChange={(value) => {
            library = value ?? "";
            invalidate();
          }}
        />
      </div>
      <div class="min-w-0 flex-[1_1_15rem] space-y-1">
        <label
          for={`${id}-search`}
          class="block text-meta text-text-muted"
        >
          Search destination titles
        </label>
        <div class="flex min-w-0 items-center gap-2">
          <TextInput
            id={`${id}-search`}
            class="min-w-0 flex-1"
            value={query}
            disabled={saving}
            oninput={(event) => {
              query = event.currentTarget.value;
              invalidate();
            }}
          />
          <Button
            type="submit"
            loading={searching}
            icon={Search}
            disabled={!library || !query.trim() || saving}
          >
            Search
          </Button>
        </div>
      </div>
    </form>
    {#if entries?.length}
      <Select
        ariaLabel="Matching destination item"
        value={targetKey}
        disabled={saving}
        items={entries.map(({ item }) => ({ value: item.key, label: item.title, description: item.key }))}
        onValueChange={select}
      />
      {#if target && target.references.length > 1}
        <Select
          ariaLabel="Destination reference"
          bind:value={targetReference}
          disabled={saving}
          items={target.references
            .filter((candidate) => candidate !== reference)
            .map((candidate) => ({ value: candidate, label: candidate }))}
        />
      {/if}
      {#if targetReference}<div class="flex flex-wrap items-center justify-between gap-2">
          <p class="wrap-anywhere font-mono text-meta text-text-muted">{targetReference}</p>
          <Button
            size="sm"
            variant="primary"
            loading={saving}
            onclick={() => void save()}
          >
            Save mapping
          </Button>
        </div>{/if}
    {:else if entries}
      <p class="text-meta text-text-muted">No matching titles with a usable reference.</p>
    {/if}
  {:else}
    <p class="text-label text-text-muted">No destination libraries available.</p>
  {/if}
  {#if error}<Notice>{error}</Notice>{/if}
</section>
