<script lang="ts">
import { ApiRequestError, getErrorMessage } from "$/lib/api/client";
import {
  createConnection,
  describeProvider,
  getConfiguration,
  reconfigureConnection,
  renameConnection,
  type ConnectionConfigurationResponse,
  type ConnectionResponse,
} from "$/lib/api/generated/client";
import Button from "$/lib/components/Button.svelte";
import Field from "$/lib/components/Field.svelte";
import Notice from "$/lib/components/Notice.svelte";
import { untrack } from "svelte";

type Props = {
  provider: string;
  connection?: ConnectionResponse;
  onsaved: () => void;
};

let { provider, connection, onsaved }: Props = $props();

const configuration = untrack(load);
let displayName = $state(untrack(() => connection?.displayName ?? provider));
let settings = $state<Record<string, string>>({});
let busy = $state(false);
let error = $state("");
let problems = $state.raw<Record<string, string>>({});

async function load(): Promise<ConnectionConfigurationResponse> {
  if (!connection) return { fields: await describeProvider(provider), settings: {} };
  const configuration = await getConfiguration(connection.id);
  settings = { ...configuration.settings };
  return configuration;
}

async function submit(event: SubmitEvent) {
  event.preventDefault();
  busy = true;
  error = "";
  problems = {};
  try {
    const filled = Object.fromEntries(Object.entries(settings).filter(([, value]) => value));
    if (connection) {
      await reconfigureConnection(connection.id, { settings: filled });
      await renameConnection(connection.id, { displayName });
    } else {
      await createConnection({ providerId: provider, displayName, settings: filled });
    }
    onsaved();
  } catch (cause) {
    error = getErrorMessage(cause, "The connection could not be saved");
    if (cause instanceof ApiRequestError) {
      problems = Object.fromEntries(cause.fieldProblems.map(({ path, message }) => [path, message]));
    }
  } finally {
    busy = false;
  }
}
</script>

{#await configuration}
  <p class="text-muted">Loading&hellip;</p>
{:then { fields }}
  <form
    class="grid max-w-md gap-3"
    onsubmit={submit}
  >
    <Field
      label="Name"
      required
      bind:value={displayName}
    />
    {#each fields as field (field.key)}
      <Field
        label={field.displayName}
        type={field.secret ? "password" : "text"}
        autocomplete="off"
        placeholder={connection && field.secret ? "Leave empty to keep the current one" : field.placeholder}
        required={field.required && !(connection && field.secret)}
        problem={problems[field.key]}
        bind:value={settings[field.key]}
      />
    {/each}
    {#if error}<Notice>{error}</Notice>{/if}
    <div>
      <Button
        type="submit"
        disabled={busy}>{busy ? "Connecting\u2026" : connection ? "Save" : "Connect"}</Button
      >
    </div>
  </form>
{:catch error}
  <Notice>{error.message}</Notice>
{/await}
