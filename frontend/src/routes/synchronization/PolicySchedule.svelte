<script lang="ts">
import { Checkbox, Panel, TextInput } from "@trakkin/svelte";
import type { Schedule } from "#/lib/api/generated/client.ts";
import {
  cronFields,
  cronParts,
  cronPreview,
  defaultCronParts,
  updateCronPart,
} from "#/lib/presentation/policy-schedule.ts";
import PolicyCronField from "#/routes/synchronization/PolicyCronField.svelte";

type Props = {
  schedule: Schedule;
  enabled: boolean;
  review: boolean;
  problem?: string;
};

let { schedule = $bindable(), enabled = $bindable(), review = $bindable(), problem = "" }: Props = $props();

const id = $props.id();
const expression = $derived(schedule.kind === "cron" ? schedule.expression : "");
const parts = $derived(cronParts(expression));
const timerActive = $derived(enabled && schedule.kind === "cron");
let now = $state(new Date());
const preview = $derived(cronPreview(expression, now));
const nextRun = $derived(timerActive ? preview?.next?.toISOString() : undefined);

$effect(() => {
  if (!timerActive) return;
  now = new Date();
  const timer = setInterval(() => (now = new Date()), 15_000);
  return () => clearInterval(timer);
});

function setExpression(value: string) {
  now = new Date();
  schedule = value.trim() ? { kind: "cron", expression: value } : { kind: "manual" };
}

function updateField(index: number, value: string) {
  const current = expression ? parts : defaultCronParts;
  if (current) setExpression(updateCronPart(current, index, value));
}
</script>

<div class="flex flex-wrap gap-3">
  <Panel
    class="min-w-0 flex-[1_1_20rem] divide-y divide-border-subtle pb-3"
    role="group"
    aria-label="Run options"
  >
    <label class="flex items-start gap-2.5 px-4 py-3.5">
      <Checkbox
        class="mt-0.5"
        bind:checked={enabled}
        aria-label="Enable automatic runs"
      />
      <span>
        <span class="block text-label font-medium">Enable automatic runs</span>
        <span class="block text-meta text-text-muted">
          Run when a source or mapping changes, or on the schedule below.
        </span>
      </span>
    </label>
    <label class="flex items-start gap-2.5 border-b border-border-subtle px-4 py-3.5">
      <Checkbox
        class="mt-0.5"
        title="Review changes before applying"
        bind:checked={review}
      />
      <span class="text-label font-medium">Review changes before applying</span>
    </label>
  </Panel>
  <Panel
    class="min-w-0 flex-[1_1_20rem] px-3 py-4 sm:px-4"
    role="group"
    aria-label="Cron timer"
  >
    <div class="mx-auto max-w-xl text-center">
      <div class="mb-3 min-h-11 space-y-1">
        <p
          id={`${id}-summary`}
          class="text-heading font-semibold text-text-primary"
        >
          {expression ? (preview?.description ?? "Cron schedule") : "No timer"}
        </p>
        {#if nextRun}
          <p class="text-meta text-text-muted">
            Next: <time
              class="font-mono"
              datetime={nextRun}
            >
              {nextRun.slice(0, 16).replace("T", " ")} UTC
            </time>
          </p>
        {:else if expression && !enabled}
          <p class="text-meta text-text-muted">Automatic runs are off.</p>
        {/if}
      </div>
      <label
        class="sr-only"
        for={`${id}-expression`}
      >
        Cron expression (UTC)
      </label>
      <TextInput
        id={`${id}-expression`}
        class="h-12 text-center font-mono text-xl tracking-wider"
        maxlength={256}
        placeholder="e.g. 0 9 * * *"
        spellcheck={false}
        autocomplete="off"
        autocapitalize="off"
        aria-invalid={!!problem}
        aria-describedby={problem ? `${id}-error` : `${id}-summary`}
        value={expression}
        oninput={(event) => setExpression(event.currentTarget.value)}
      />
      <div
        class="mt-1 flex flex-wrap justify-center gap-x-2 sm:gap-x-4"
        role="group"
        aria-label="Cron fields"
      >
        {#each cronFields as field, index (field.label)}
          <PolicyCronField
            {field}
            value={parts?.[index] ?? ""}
            disabled={!!expression && !parts}
            onapply={(value) => updateField(index, value)}
          />
        {/each}
      </div>
      {#if problem}<p
          id={`${id}-error`}
          class="mt-1 text-meta text-danger"
        >
          {problem}
        </p>{/if}
    </div>
  </Panel>
</div>
