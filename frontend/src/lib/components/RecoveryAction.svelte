<script lang="ts">
import { goto } from "$app/navigation";
import { resolve } from "$app/paths";
import History from "@lucide/svelte/icons/history";
import { Button, Checkbox, Notice, Select } from "@trakkin/svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { recover, type Protection, type RecoveryTarget } from "#/lib/api/generated/client.ts";
import { sessionRequest } from "#/lib/state/session.ts";

let { target, disabled = false }: { target: RecoveryTarget; disabled?: boolean } = $props();
let protection = $state<Protection>("until_sources_change");
let includeRemovals = $state(false);
let busy = $state(false);
let error = $state("");

async function preview() {
  if (busy || disabled) return;
  busy = true;
  error = "";
  const { signal } = sessionRequest();
  try {
    const { run } = await recover({ target, protection, includeRemovals }, { signal });
    if (!signal.aborted) await goto(resolve("synchronization") + "?run=" + run.id);
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Could not start the comparison.");
  } finally {
    busy = false;
  }
}
</script>

<div class="space-y-3 rounded-control border border-border-subtle p-3">
  <p class="text-meta text-text-secondary">
    {#if target.kind === "run"}Undo keeps later edits and skips changes Trakkin can't verify.{:else}Review saved values
      against the current library before replacing newer edits.{/if}
    Activity, notifications and provider history may be permanent.
  </p>
  <Select
    ariaLabel="Protect restored values"
    value={protection}
    items={[
      { value: "until_sources_change", label: "Lock until sources change" },
      { value: "permanent", label: "Lock permanently" },
      { value: "none", label: "Do not lock" },
    ]}
    onValueChange={(value) => (protection = value as Protection)}
  />
  {#if target.kind !== "item"}
    <label class="flex items-center gap-2 text-label">
      <Checkbox
        checked={includeRemovals}
        onCheckedChange={(value) => (includeRemovals = value)}
      />
      Include verified additions for separate removal review
    </label>
  {/if}
  {#if error}<Notice tone="warning">{error}</Notice>{/if}
  <Button
    size="sm"
    icon={History}
    loading={busy}
    {disabled}
    onclick={() => void preview()}
  >
    {target.kind === "run"
      ? "Preview undo"
      : target.kind === "library"
        ? "Preview library restore"
        : "Preview item restore"}
  </Button>
</div>
