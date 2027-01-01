<script lang="ts">
import ArrowDown from "@lucide/svelte/icons/arrow-down";
import ArrowUp from "@lucide/svelte/icons/arrow-up";
import { Button, Dialog, IconButton, LoadingState, Notice, SectionHeading, Switch } from "@trakkin/svelte";
import { countLabel } from "@trakkin/svelte/format";
import { onDestroy, onMount } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { getIdentifierSettings, updateIdentifierSettings } from "#/lib/api/generated/client.ts";

type Props = { libraryId: string; libraryName: string; onsaved?: () => void; onclose: () => void };

let { libraryId, libraryName, onsaved, onclose }: Props = $props();

const lifetime = new AbortController();
let counts = $state<Map<string, number>>();
let preferred = $state<string[]>([]);
let ignored = $state<string[]>([]);
let busy = $state(false);
let error = $state("");
const others = $derived(
  [...new Set([...(counts?.keys() ?? []), ...ignored])].filter((namespace) => !preferred.includes(namespace)),
);

onMount(async () => {
  try {
    const settings = await getIdentifierSettings(libraryId, { signal: lifetime.signal });
    counts = new Map(settings.namespaces.map(({ namespace, items }) => [namespace, items]));
    preferred = settings.preferred;
    ignored = settings.ignored;
  } catch (cause) {
    if (!lifetime.signal.aborted) error = getErrorMessage(cause, "Couldn't load identifier settings.");
  }
});
onDestroy(() => lifetime.abort());

function move(index: number, offset: number) {
  const next = [...preferred];
  [next[index], next[index + offset]] = [next[index + offset], next[index]];
  preferred = next;
}

function use(namespace: string, used: boolean) {
  ignored = used ? ignored.filter((item) => item !== namespace) : [...ignored, namespace];
  if (!used) preferred = preferred.filter((item) => item !== namespace);
}

async function save() {
  if (busy) return;
  busy = true;
  error = "";
  try {
    await updateIdentifierSettings(libraryId, { preferred, ignored }, { signal: lifetime.signal });
    onsaved?.();
    onclose();
  } catch (cause) {
    if (!lifetime.signal.aborted) error = getErrorMessage(cause, "Couldn't save identifier settings.");
  } finally {
    busy = false;
  }
}
</script>

{#snippet row(namespace: string, index?: number)}
  <li class="flex items-center gap-2 py-2">
    <Switch
      size="xs"
      checked={!ignored.includes(namespace)}
      aria-label={`Match through ${namespace}`}
      disabled={busy}
      onCheckedChange={(checked) => use(namespace, checked)}
    />
    <span class="min-w-0 flex-1">
      <code class="block wrap-anywhere text-meta text-text-secondary">{namespace}</code>
      <span class="text-meta text-text-muted">{countLabel(counts?.get(namespace) ?? 0, "item")}</span>
    </span>
    {#if index === undefined}
      <Button
        size="xs"
        variant="ghost"
        aria-label={`Prefer ${namespace}`}
        disabled={busy || ignored.includes(namespace)}
        onclick={() => (preferred = [...preferred, namespace])}
      >
        Prefer
      </Button>
    {:else}
      <IconButton
        size="xs"
        variant="ghost"
        icon={ArrowUp}
        label={`Move ${namespace} up`}
        disabled={busy || index === 0}
        onclick={() => move(index, -1)}
      />
      <IconButton
        size="xs"
        variant="ghost"
        icon={ArrowDown}
        label={`Move ${namespace} down`}
        disabled={busy || index === preferred.length - 1}
        onclick={() => move(index, 1)}
      />
      <Button
        size="xs"
        variant="ghost"
        aria-label={`Unpin ${namespace}`}
        disabled={busy}
        onclick={() => (preferred = preferred.filter((item) => item !== namespace))}
      >
        Unpin
      </Button>
    {/if}
  </li>
{/snippet}

<Dialog.Root
  open
  onOpenChange={(value) => {
    if (!value && !busy) onclose();
  }}
>
  <Dialog.Drawer
    size="sm"
    escapeKeydownBehavior={busy ? "ignore" : "close"}
    interactOutsideBehavior={busy ? "ignore" : "close"}
  >
    <Dialog.Header
      title="Match order"
      closeLabel="Close match order"
      disabled={busy}
      {onclose}
    />
    <Dialog.Description class="sr-only">Choose which identifiers {libraryName} matches through.</Dialog.Description>
    <Dialog.Body class="space-y-(--dialog-padding)">
      <p class="text-label leading-5 text-text-muted">
        Items in {libraryName} match through their own identifiers first. For each library those don't reach, Trakkin uses
        the first other identifier, in this order, that does. Turned-off namespaces never decide a match.
      </p>
      {#if error}<Notice>{error}</Notice>{/if}
      {#if !counts}
        {#if !error}
          <LoadingState
            inline
            label="Loading identifiers&hellip;"
          />
        {/if}
      {:else}
        {#if preferred.length}
          <section aria-label="Preferred namespaces">
            <SectionHeading level={3}>Preferred, in order</SectionHeading>
            <ol class="divide-y divide-border-subtle">
              {#each preferred as namespace, index (namespace)}{@render row(namespace, index)}{/each}
            </ol>
          </section>
        {/if}
        <section aria-label="Other namespaces">
          <SectionHeading level={3}>
            {preferred.length ? "After those, in provider order" : "Provider order"}
          </SectionHeading>
          {#if others.length}
            <ul class="divide-y divide-border-subtle">
              {#each others as namespace (namespace)}{@render row(namespace)}{/each}
            </ul>
          {:else}
            <p class="mt-2 text-label text-text-muted">No other identifiers are listed for this library.</p>
          {/if}
        </section>
      {/if}
    </Dialog.Body>
    <Dialog.Footer>
      <Button
        variant="ghost"
        disabled={busy || !counts || (!preferred.length && !ignored.length)}
        onclick={() => {
          preferred = [];
          ignored = [];
        }}
      >
        Reset
      </Button>
      <Button
        variant="ghost"
        disabled={busy}
        onclick={onclose}
      >
        Cancel
      </Button>
      <Button
        variant="primary"
        loading={busy}
        disabled={!counts}
        onclick={save}
      >
        Save changes
      </Button>
    </Dialog.Footer>
  </Dialog.Drawer>
</Dialog.Root>
