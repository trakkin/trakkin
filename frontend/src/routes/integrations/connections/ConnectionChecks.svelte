<script lang="ts">
import Save from "@lucide/svelte/icons/save";
import { Button, Checkbox, Chip, Notice, Panel } from "@trakkin/svelte";
import { tick } from "svelte";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import type { ConnectionDirectoryEntry } from "#/lib/api/connections.ts";
import { changeConnectionChecks, type ConnectionChecks } from "#/lib/api/generated/client.ts";
import { cronFieldCountError } from "#/lib/presentation/cron.ts";
import CronInput from "#/routes/integrations/connections/CronInput.svelte";

type Props = {
  connection: ConnectionDirectoryEntry;
  /** What following does. Null if the service can't be followed, undefined if that's unknown. */
  follow?: string | null;
  signal: AbortSignal;
  onsaved: (checks: ConnectionChecks) => void;
};

let { connection, follow, signal, onsaved }: Props = $props();

const id = $props.id();
let form = $state<HTMLFormElement>();
let draft = $state<ConnectionChecks>();
let saving = $state(false);
let saved = $state(false);
let error = $state("");
let problem = $state("");
const checks = $derived(draft ?? connection.checks);
const dirty = $derived(JSON.stringify(checks) !== JSON.stringify(connection.checks));

function edit(value?: ConnectionChecks) {
  draft = value;
  error = "";
  problem = "";
  saved = false;
}

async function reject(message: string) {
  problem = message;
  await tick();
  form?.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
}

async function save(event: SubmitEvent) {
  event.preventDefault();
  if (saving || !dirty) return;
  error = "";
  const incomplete = cronFieldCountError(checks.timer ?? "");
  if (incomplete) return reject(incomplete);
  saving = true;
  try {
    const updated = await changeConnectionChecks(connection.id, checks, { signal });
    if (signal.aborted) return;
    onsaved(updated.checks);
    saved = true;
  } catch (cause) {
    if (signal.aborted) return;
    const rejected =
      cause instanceof ApiRequestError ? cause.fieldProblems.find(({ path }) => path === "timer") : undefined;
    if (rejected) await reject(rejected.message);
    else error = getErrorMessage(cause, "Could not save when to check for changes.");
  } finally {
    saving = false;
  }
}
</script>

<form
  class="page-gutter border-t border-border-subtle py-3"
  aria-labelledby={`${id}-heading`}
  bind:this={form}
  novalidate
  onsubmit={save}
>
  <div class="flex min-h-7 flex-wrap items-center justify-between gap-x-3">
    <h3
      id={`${id}-heading`}
      class="text-label font-medium text-text-primary"
    >
      Check for changes
    </h3>
    {#if dirty}
      <div class="flex gap-1">
        <Button
          size="sm"
          variant="ghost"
          disabled={saving}
          onclick={() => edit()}
        >
          Cancel
        </Button>
        <Button
          type="submit"
          size="sm"
          variant="ghost"
          icon={Save}
          loading={saving}
        >
          Save checks
        </Button>
      </div>
    {:else if saved}
      <span
        role="status"
        class="text-meta text-success"
      >
        Checks saved
      </span>
    {/if}
  </div>
  <Panel class="mt-2 grid divide-y divide-border-subtle lg:grid-cols-2 lg:divide-x lg:divide-y-0">
    <div class="flex flex-col justify-between gap-4 px-3 py-4 sm:px-4">
      <label class={["flex items-start gap-2.5", follow === null && "cursor-not-allowed"]}>
        <Checkbox
          class="mt-0.5"
          aria-label="Follow changes"
          disabled={saving || follow === null}
          bind:checked={() => follow !== null && checks.follow, (follow) => edit({ ...checks, follow })}
        />
        <span class="min-w-0 flex-1">
          <span class="flex items-center justify-between gap-2 text-label font-medium">
            <span class={[follow === null && "text-text-disabled"]}>Follow changes</span>
            {#if follow === null}<Chip size="xs">Not supported</Chip>{/if}
          </span>
          <span class={["mt-2 block text-meta", follow === null ? "text-text-muted" : "text-text-secondary"]}>
            {follow
              ? `Trakkin ${follow}.`
              : follow === null
                ? "This service can't report changes between scans."
                : "Trakkin looks for changes between scans, if the service supports it."}
          </span>
          {#if follow}
            <span class="mt-1 block text-meta text-text-muted">
              Only while an automatic policy reads from the library. Starts with a full scan to catch up.
            </span>
          {/if}
        </span>
      </label>
      <p class="text-meta text-text-muted">
        With {follow === null ? "the timer" : "both"} off, Trakkin only checks when you scan a library or run a policy.
      </p>
    </div>
    <div class="px-3 py-4 sm:px-4">
      <CronInput
        bind:expression={
          () => checks.timer ?? "", (expression) => edit({ ...checks, timer: expression.trim() ? expression : null })
        }
        {problem}
      />
    </div>
  </Panel>
  {#if error}<Notice class="mt-3">{error}</Notice>{/if}
</form>
