<script lang="ts">
import Library from "@lucide/svelte/icons/library";
import ListOrdered from "@lucide/svelte/icons/list-ordered";
import ScanLine from "@lucide/svelte/icons/scan-line";
import { Button, Checkbox, Notice } from "@trakkin/svelte";
import { sentenceLabel } from "@trakkin/svelte/format";
import { onDestroy } from "svelte";
import { requireCompletedScan, waitForScan } from "#/lib/api/catalog.ts";
import { getErrorMessage } from "#/lib/api/client.ts";
import { startScan, type ConnectionLibrary } from "#/lib/api/generated/client.ts";
import IdentifierPrecedence from "#/lib/components/catalog/IdentifierPrecedence.svelte";
import { librarySummary } from "#/lib/presentation/connections.ts";
import { catalogHref } from "#/lib/presentation/links.ts";

type Props = {
  library: ConnectionLibrary;
  connectionId: string;
  selected: boolean;
  disabled: boolean;
  onselect: (included: boolean) => void;
};

let { library, connectionId, selected, disabled, onselect }: Props = $props();

const lifetime = new AbortController();
let scanning = $state(false);
let ordering = $state(false);
let error = $state("");

onDestroy(() => lifetime.abort());

async function scan() {
  if (scanning || !library.included || library.availability !== "available") return;
  scanning = true;
  error = "";
  const { signal } = lifetime;
  try {
    const result = await waitForScan(await startScan(library.id, { signal }), signal);
    requireCompletedScan(result);
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "The scan failed.");
  } finally {
    if (!signal.aborted) scanning = false;
  }
}
</script>

<div class="page-gutter interactive-row grid items-center gap-2 py-2.5 @2xl:grid-cols-[minmax(0,1fr)_auto]">
  <label class="flex min-w-0 cursor-pointer items-center gap-2.5">
    <Checkbox
      checked={selected}
      {disabled}
      onCheckedChange={onselect}
      aria-label={`Include ${library.displayName} (${library.accountDisplayName})`}
    />
    <span class="min-w-0">
      <span class="block wrap-anywhere text-label font-medium text-text-secondary">{library.displayName}</span>
      <span class="mt-0.5 block wrap-anywhere text-meta text-text-muted">
        {sentenceLabel(library.kind.name)} &middot; {librarySummary(library)}
      </span>
    </span>
  </label>
  <div class="control-group flex-wrap @max-2xl:pl-6">
    {#if library.included && library.availability === "available"}
      <Button
        size="sm"
        variant="ghost"
        icon={Library}
        href={catalogHref(connectionId, library.id)}
        aria-label={`Open ${library.displayName} in catalog`}
      >
        Catalog
      </Button>
    {/if}
    <Button
      icon={ListOrdered}
      disabled={disabled || !library.included}
      onclick={() => (ordering = true)}
      size="sm"
      variant="ghost"
    >
      Match order
    </Button>
    <Button
      loading={scanning}
      icon={ScanLine}
      disabled={disabled || !library.included || library.availability !== "available"}
      onclick={scan}
      size="sm"
      variant="ghost"
    >
      Scan
    </Button>
  </div>
  {#if error}
    <Notice class="col-span-full">{error}</Notice>
  {/if}
</div>
{#if ordering}
  <IdentifierPrecedence
    libraryId={library.id}
    libraryName={library.displayName}
    onclose={() => (ordering = false)}
  />
{/if}
