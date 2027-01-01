<script lang="ts">
import { Field, Switch, TextInput } from "@trakkin/svelte";
import type { ProviderSourceChecks } from "#/lib/api/generated/client.ts";

type Props = {
  checks: ProviderSourceChecks;
  disabled: boolean;
};

let { checks = $bindable(), disabled }: Props = $props();

const id = $props.id();
</script>

<div class="flex flex-wrap items-end gap-x-6 gap-y-2">
  <div class="flex min-h-(--control-height) items-center gap-2 text-label">
    <Switch
      {id}
      {disabled}
      checked={checks.enabled}
      onCheckedChange={(enabled) => (checks = { ...checks, enabled })}
    />
    <label for={id}>Automatic update checks</label>
  </div>
  <Field label="Check interval (minutes)">
    <TextInput
      class="w-40"
      type="number"
      min={1}
      max={2147483647}
      step={1}
      required
      {disabled}
      value={Number.isNaN(checks.intervalMinutes) ? undefined : checks.intervalMinutes}
      oninput={(event) => (checks = { ...checks, intervalMinutes: event.currentTarget.valueAsNumber })}
    />
  </Field>
</div>
