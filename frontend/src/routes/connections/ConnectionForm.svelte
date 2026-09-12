<script lang="ts">
import { ApiRequestError, getErrorMessage } from "$/lib/api/client";
import {
  inspectConnection,
  reconfigureConnection,
  renameConnection,
  startSourceDiscovery,
  type ConnectionResponse,
} from "$/lib/api/generated/client";
import { Button, Field, LoadingState, Notice, TextInput } from "@trakkin/svelte";
import { untrack } from "svelte";

type Props = {
  connection: ConnectionResponse;
  onsaved: () => void;
};

let { connection, onsaved }: Props = $props();

const configuration = untrack(load);
let displayName = $state(untrack(() => connection.displayName));
let settings = $state<Record<string, string>>({});
let secrets = $state<Record<string, string>>({});
let busy = $state(false);
let error = $state("");
let problems = $state.raw<Record<string, string>>({});

async function load() {
  const configuration = await inspectConnection(connection.id);
  settings = { ...configuration.settings };
  return configuration;
}

async function submit(event: SubmitEvent) {
  event.preventDefault();
  busy = true;
  error = "";
  problems = {};
  try {
    const filled = (values: Record<string, string>) =>
      Object.fromEntries(Object.entries(values).filter(([, value]) => value));
    await reconfigureConnection(connection.id, { settings: filled(settings), secretPatches: filled(secrets) });
    await renameConnection(connection.id, { displayName });
    await startSourceDiscovery(connection.id);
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
  <LoadingState inline />
{:then { fields, configuredSecretKeys }}
  <form
    class="grid max-w-md gap-3"
    onsubmit={submit}
  >
    <Field label="Name">
      <TextInput
        required
        bind:value={displayName}
      />
    </Field>
    {#each fields as field (field.key)}
      <Field label={field.displayName}>
        {#if field.secret}
          {@const stored = configuredSecretKeys.includes(field.key)}
          <TextInput
            type="password"
            autocomplete="off"
            placeholder={stored ? "Leave empty to keep the current one" : field.placeholder}
            required={field.required && !stored}
            aria-invalid={problems[field.key] ? true : undefined}
            bind:value={secrets[field.key]}
          />
        {:else}
          <TextInput
            autocomplete="off"
            placeholder={field.placeholder}
            required={field.required}
            aria-invalid={problems[field.key] ? true : undefined}
            bind:value={settings[field.key]}
          />
        {/if}
        {#if problems[field.key]}<span class="text-danger">{problems[field.key]}</span>{/if}
      </Field>
    {/each}
    {#if error}<Notice>{error}</Notice>{/if}
    <div>
      <Button
        type="submit"
        variant="primary"
        loading={busy}>Save</Button
      >
    </div>
  </form>
{:catch error}
  <Notice>{getErrorMessage(error, "The settings could not be loaded")}</Notice>
{/await}
