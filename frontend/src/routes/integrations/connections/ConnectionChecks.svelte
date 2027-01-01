<script lang="ts">
import RefreshCw from "@lucide/svelte/icons/refresh-cw";
import { Checkbox, Notice, Panel, SectionHeading } from "@trakkin/svelte";
import { tick } from "svelte";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import {
  updateConnectionChecks,
  type ConnectionChecks,
  type ConnectionDirectoryEntry,
} from "#/lib/api/generated/client.ts";
import SectionSaveActions from "#/lib/components/SectionSaveActions.svelte";
import { cronFieldCountError } from "#/lib/presentation/cron.ts";
import CronInput from "#/routes/integrations/connections/CronInput.svelte";

type Props = {
  connection: ConnectionDirectoryEntry;
  scans: Record<string, string[]>;
  signal: AbortSignal;
  onsaved: (checks: ConnectionChecks) => void;
};

let { connection, scans, signal, onsaved }: Props = $props();

const id = $props.id();
let form = $state<HTMLFormElement>();
let draft = $state<ConnectionChecks>();
let busy = $state(false);
let saved = $state(false);
let error = $state("");
let problem = $state("");
const checks = $derived(draft ?? connection.checks);
const schedules = $derived(Object.entries(scans));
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
  if (busy || !dirty) return;
  error = "";
  const incomplete = cronFieldCountError(checks.timer ?? "");
  if (incomplete) return reject(incomplete);
  busy = true;
  try {
    const updated = await updateConnectionChecks(connection.id, checks, { signal });
    if (signal.aborted) return;
    onsaved(updated.checks);
    saved = true;
  } catch (cause) {
    if (signal.aborted) return;
    const rejected =
      cause instanceof ApiRequestError ? cause.fieldProblems.find(({ path }) => path === "timer") : undefined;
    if (rejected) await reject(rejected.message);
    else error = getErrorMessage(cause, "Couldn't save when to check for changes.");
  } finally {
    busy = false;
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
  <SectionHeading
    id={`${id}-heading`}
    level={3}
    icon={RefreshCw}
    class="min-h-7"
  >
    Check for changes
    {#snippet actions()}
      <SectionSaveActions
        label="checks"
        {dirty}
        {saved}
        {busy}
        oncancel={() => edit()}
      />
    {/snippet}
  </SectionHeading>
  <Panel class="mt-2 grid divide-y divide-border-subtle lg:grid-cols-2 lg:divide-x lg:divide-y-0">
    <div class="flex flex-col justify-between gap-4 px-3 py-4 sm:px-4">
      <label class="flex cursor-pointer items-start gap-2.5">
        <Checkbox
          class="mt-0.5"
          aria-label="Automatic scanning"
          disabled={busy}
          bind:checked={() => checks.automatic, (automatic) => edit({ ...checks, automatic })}
        />
        <span class="min-w-0 flex-1">
          <span class="text-label font-medium">Automatic scanning</span>
          {#each schedules as [description, names] (description)}
            <span class="mt-1.5 block text-meta text-text-secondary">
              {#if schedules.length > 1}<strong>{names.join(", ")}.</strong>
              {/if}{description}
            </span>
          {:else}
            <span class="mt-1.5 block text-meta text-text-secondary">
              Use each library's refresh interval and check for changes when supported.
            </span>
          {/each}
        </span>
      </label>
      <p class="text-meta text-text-muted">
        The timer schedules full scans independently. Webhooks work even with both options off.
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
