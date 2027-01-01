<script lang="ts">
import { Button, TextInput } from "@trakkin/svelte";
import { cronFields, cronParts, cronPreview, defaultCronParts, updateCronPart } from "#/lib/presentation/cron.ts";
import CronField from "#/routes/integrations/connections/CronField.svelte";

type Props = {
  expression: string;
  problem: string;
};

let { expression = $bindable(), problem }: Props = $props();

const presets = [
  { label: "Off", expression: "", pattern: /^$/ },
  { label: "Hourly", expression: "0 * * * *", pattern: /^\d+ \* \* \* \*$/ },
  { label: "Every 6 hours", expression: "0 */6 * * *", pattern: /^\d+ \*\/6 \* \* \*$/ },
  { label: "Daily", expression: "0 0 * * *", pattern: /^\d+ \d+ \* \* \*$/ },
];
const id = $props.id();
let now = $state(new Date());
const parts = $derived(cronParts(expression));
const preview = $derived(cronPreview(expression, now));
const nextScan = $derived(preview?.next?.toISOString());

$effect(() => {
  const timer = setInterval(() => (now = new Date()), 15_000);
  return () => clearInterval(timer);
});

function updateField(index: number, value: string) {
  const current = expression ? parts : defaultCronParts;
  if (current) expression = updateCronPart(current, index, value);
}
</script>

<div class="mx-auto max-w-xl">
  <div class="flex flex-wrap items-center justify-between gap-2">
    <label
      class="text-label font-medium"
      for={id}
    >
      Timer <span class="text-meta text-text-muted">(UTC)</span>
    </label>
    <div
      class="flex flex-wrap gap-1"
      role="group"
      aria-label="Timer presets"
    >
      {#each presets as preset (preset.label)}
        {const selected = $derived(preset.pattern.test(expression.trim()))}
        <Button
          size="xs"
          aria-pressed={selected}
          variant={selected ? "primary" : "ghost"}
          onclick={() => (expression = preset.expression)}
        >
          {preset.label}
        </Button>
      {/each}
    </div>
  </div>
  <div class="my-2 space-y-1">
    <p
      id={`${id}-summary`}
      class="text-meta text-text-secondary"
    >
      {expression ? (preview?.description ?? "Cron schedule") : "No timer"}
    </p>
    {#if nextScan}
      <p class="text-meta text-text-muted">
        Next scan
        <time
          class="font-mono"
          datetime={nextScan}
        >
          {nextScan.slice(0, 16).replace("T", " ")} UTC
        </time>
      </p>
    {/if}
  </div>
  <TextInput
    {id}
    aria-label="Cron expression (UTC)"
    class="text-center font-mono tracking-wider"
    maxlength={256}
    placeholder="e.g. 0 9 * * *"
    spellcheck={false}
    autocomplete="off"
    autocapitalize="off"
    aria-invalid={!!problem}
    aria-describedby={problem ? `${id}-error` : `${id}-summary`}
    bind:value={expression}
  />
  <div
    class="mt-1 flex flex-wrap justify-center gap-x-2 sm:gap-x-4"
    role="group"
    aria-label="Cron fields"
  >
    {#each cronFields as field, index (field.label)}
      <CronField
        {field}
        value={parts?.[index] ?? ""}
        disabled={!!expression && !parts}
        onapply={(value) => updateField(index, value)}
      />
    {/each}
  </div>
  {#if problem}
    <p
      id={`${id}-error`}
      class="mt-1 text-meta text-danger"
    >
      {problem}
    </p>
  {/if}
</div>
