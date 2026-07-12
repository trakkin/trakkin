<script lang="ts">
import { ApiError, createConnection, listSettings, type Connection } from "$/lib/api";
import Button from "$/lib/components/Button.svelte";
import Field from "$/lib/components/Field.svelte";
import Notice from "$/lib/components/Notice.svelte";
import { untrack } from "svelte";

type Props = {
  provider: string;
  oncreated: (connection: Connection) => void;
};

let { provider, oncreated }: Props = $props();

const fields = $derived(listSettings(provider));
let displayName = $state(untrack(() => provider));
let settings = $state<Record<string, string>>({});
let busy = $state(false);
let error = $state("");
let problems = $state.raw<Record<string, string>>({});

async function submit(event: SubmitEvent) {
  event.preventDefault();
  busy = true;
  error = "";
  problems = {};
  try {
    const filled = Object.entries(settings).filter(([, value]) => value);
    oncreated(await createConnection({ providerId: provider, displayName, settings: Object.fromEntries(filled) }));
  } catch (cause) {
    error = cause instanceof Error ? cause.message : "The connection could not be added";
    if (cause instanceof ApiError)
      problems = Object.fromEntries(cause.fields.map(({ path, message }) => [path, message]));
  } finally {
    busy = false;
  }
}
</script>

{#await fields}
  <p class="text-muted">Loading&hellip;</p>
{:then fields}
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
        placeholder={field.placeholder}
        required={field.required}
        problem={problems[field.key]}
        bind:value={settings[field.key]}
      />
    {/each}
    {#if error}<Notice>{error}</Notice>{/if}
    <div>
      <Button
        type="submit"
        disabled={busy}>{busy ? "Connecting\u2026" : "Connect"}</Button
      >
    </div>
  </form>
{:catch error}
  <Notice>{error.message}</Notice>
{/await}
