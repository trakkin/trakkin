<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import {
  inspectConnection,
  reconfigureConnection,
  renameConnection,
  startSourceDiscovery,
  type ConnectionResponse,
} from "$/lib/api/generated/client";
import { configurationInput, type FieldDrafts, inspectionDrafts } from "$/routes/connections/fields";
import SchemaFields from "$/routes/connections/SchemaFields.svelte";
import { Button, Field, LoadingState, Notice, TextInput } from "@trakkin/svelte";
import { untrack } from "svelte";

type Props = {
  connection: ConnectionResponse;
  onsaved: () => void;
};

let { connection, onsaved }: Props = $props();

const inspection = untrack(load);
let displayName = $state(untrack(() => connection.displayName));
let drafts = $state<FieldDrafts>({});
let missing = $state.raw<string[]>([]);
let busy = $state(false);
let error = $state("");

async function load() {
  const inspection = await inspectConnection(connection.id);
  drafts = inspectionDrafts(inspection);
  return inspection;
}

function update(key: string, value: string) {
  drafts = { ...drafts, [key]: value };
  missing = missing.filter((candidate) => candidate !== key);
}

async function submit(event: SubmitEvent) {
  event.preventDefault();
  error = "";
  try {
    const input = configurationInput(await inspection, drafts);
    missing = input.missing;
    if (!input.value) return;
    busy = true;
    await reconfigureConnection(connection.id, input.value);
    await renameConnection(connection.id, { displayName });
    await startSourceDiscovery(connection.id);
    onsaved();
  } catch (cause) {
    error = getErrorMessage(cause, "The connection could not be saved");
  } finally {
    busy = false;
  }
}
</script>

{#await inspection}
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
    <SchemaFields
      id={connection.id}
      {fields}
      {drafts}
      {missing}
      savedSecrets={configuredSecretKeys}
      onupdate={update}
    />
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
