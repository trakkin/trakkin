<script lang="ts">
import { AlertDialog } from "@trakkin/svelte";
import { onDestroy, untrack } from "svelte";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import {
  deleteMapping,
  type MappingResult,
  type MappingStateResponse as MappingState,
  revertMapping,
} from "#/lib/api/generated/client.ts";

type Props = {
  open: boolean;
  claim?: MappingResult;
  /** Takes back a local change instead of deleting a local mapping. */
  revert: boolean;
  fingerprint: string;
  onremoved: (state: MappingState) => void;
  /** Loads the current mappings and returns their fingerprint. */
  onreload: () => Promise<string | undefined>;
  onrestorefocus: (event: Event) => void;
};

let { open = $bindable(), claim, revert, fingerprint, onremoved, onreload, onrestorefocus }: Props = $props();

const lifetime = new AbortController();
let busy = $state(false);
let error = $state("");
let expectedFingerprint = "";

$effect(() => {
  if (!open) return;
  error = "";
  expectedFingerprint = untrack(() => fingerprint);
});

onDestroy(() => lifetime.abort());

async function remove() {
  if (!claim || busy) return;
  busy = true;
  error = "";
  try {
    const change = revert ? revertMapping : deleteMapping;
    onremoved(await change(claim.claimId, { expectedFingerprint }, { signal: lifetime.signal }));
    open = false;
  } catch (cause) {
    error = getErrorMessage(cause, revert ? "Couldn't revert this mapping." : "Couldn't delete this mapping.");
    if (cause instanceof ApiRequestError && cause.code === "mappings_changed")
      expectedFingerprint = (await onreload()) ?? expectedFingerprint;
  } finally {
    busy = false;
  }
}
</script>

<AlertDialog.Root bind:open>
  <AlertDialog.Confirm
    title={revert ? "Revert mapping?" : "Delete mapping?"}
    variant={revert ? "primary" : "danger"}
    confirmLabel={revert ? "Revert mapping" : "Delete mapping"}
    {busy}
    {error}
    onconfirm={remove}
    onCloseAutoFocus={onrestorefocus}
  >
    {#if revert}<span class="block">Trakkin will undo your local change to this mapping.</span>{/if}
    <span class="block border-l-2 border-border-strong pl-3 font-mono wrap-anywhere text-text-secondary">
      {claim?.canonicalStatement}
    </span>
  </AlertDialog.Confirm>
</AlertDialog.Root>
