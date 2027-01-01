<script lang="ts">
import { goto } from "$app/navigation";
import History from "@lucide/svelte/icons/history";
import { Button, CheckboxField, Notice, Select } from "@trakkin/svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { recover, type Protection, type RecoveryTarget } from "#/lib/api/generated/client.ts";
import { runHref } from "#/lib/presentation/links.ts";
import { lockOptions } from "#/lib/presentation/synchronization.ts";

type Props = { target: RecoveryTarget; disabled?: boolean };

let { target, disabled = false }: Props = $props();

let protection = $state<Protection>("until_sources_change");
let includeRemovals = $state(false);
let busy = $state(false);
let error = $state("");

async function preview() {
  if (busy || disabled) return;
  busy = true;
  error = "";
  try {
    const { run } = await recover({ target, protection, includeRemovals });
    await goto(runHref(run.id));
  } catch (cause) {
    error = getErrorMessage(cause, "Couldn't start the comparison.");
  } finally {
    busy = false;
  }
}
</script>

<div class="space-y-3 rounded-control border border-border-subtle p-3">
  <p class="text-meta text-text-secondary">
    {#if target.kind === "run"}
      Undo keeps later edits and skips changes Trakkin can't verify.
    {:else}
      Review saved values against the current library before replacing newer edits.
    {/if}
    Activity, notifications and provider history may be permanent.
  </p>
  <Select
    ariaLabel="Protect restored values"
    value={protection}
    items={lockOptions}
    onValueChange={(value) => (protection = value as Protection)}
  />
  {#if target.kind !== "item"}
    <CheckboxField
      label="Include verified additions for separate removal review"
      bind:checked={includeRemovals}
    />
  {/if}
  {#if error}<Notice tone="warning">{error}</Notice>{/if}
  <Button
    size="sm"
    icon={History}
    loading={busy}
    {disabled}
    onclick={() => preview()}
  >
    {target.kind === "run"
      ? "Preview undo"
      : target.kind === "library"
        ? "Preview library restore"
        : "Preview item restore"}
  </Button>
</div>
