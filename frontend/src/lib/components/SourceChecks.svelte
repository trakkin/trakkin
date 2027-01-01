<script lang="ts">
import { Field, Switch, TextInput } from "@trakkin/svelte";
import type { CheckSchedule } from "#/lib/presentation/source-checks.ts";

type Props = {
  checks: CheckSchedule;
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
      checked={checks.automatic}
      onCheckedChange={(automatic) => (checks = { ...checks, automatic })}
    />
    <label for={id}>Automatic update checks</label>
  </div>
  <Field label="Check interval (minutes)">
    <TextInput
      class="w-40"
      type="number"
      min={1}
      max={10080}
      step={1}
      required
      disabled={disabled || !checks.automatic}
      value={checks.intervalMinutes}
      oninput={(event) => {
        const { valueAsNumber } = event.currentTarget;
        checks = { ...checks, intervalMinutes: Number.isNaN(valueAsNumber) ? undefined : valueAsNumber };
      }}
    />
  </Field>
</div>
