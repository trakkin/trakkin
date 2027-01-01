<script lang="ts">
import { Notice, TextInput } from "@trakkin/svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import SaveActions from "#/routes/admin/configuration/SaveActions.svelte";
import SettingRow from "#/routes/admin/configuration/SettingRow.svelte";

type Props = {
  label: string;
  type?: "url" | "text";
  variable: string;
  managed: boolean;
  required?: boolean;
  active?: string | null;
  value?: string | null;
  fallback: string;
  description: string;
  busy: boolean;
  onsave: (value: string | null) => Promise<string | null | undefined>;
};

let {
  label,
  type = "text",
  variable,
  managed,
  required,
  active,
  value,
  fallback,
  description,
  busy,
  onsave,
}: Props = $props();

let draft = $derived(value ?? "");
let saving = $state(false);
let saved = $state(false);
let error = $state("");
const changed = $derived(draft !== (value ?? ""));
const pending = $derived(type === "url" ? value !== active : (value ?? fallback) !== active);
const insecure = $derived.by(() => {
  if (type !== "url") return false;
  try {
    const url = new URL(draft);
    return url.protocol === "http:" && !["localhost", "127.0.0.1", "[::1]"].includes(url.hostname);
  } catch {
    return false;
  }
});

async function submit(event: SubmitEvent) {
  event.preventDefault();
  if (busy || managed || !changed) return;
  saving = true;
  error = "";
  saved = false;
  try {
    draft = (await onsave(draft || null)) ?? "";
    saved = true;
  } catch (cause) {
    error = getErrorMessage(cause, "Couldn't save this setting.");
  } finally {
    saving = false;
  }
}
</script>

<SettingRow
  {label}
  {variable}
  {description}
  {managed}
>
  <form
    class="space-y-2 text-left"
    aria-label={label}
    onsubmit={submit}
  >
    <TextInput
      {type}
      aria-label={label}
      placeholder={fallback}
      spellcheck={false}
      autocapitalize="none"
      autocomplete="off"
      bind:value={draft}
      {required}
      disabled={busy || managed}
      oninput={() => {
        error = "";
        saved = false;
      }}
    />
    {#if !managed && (pending || changed)}
      <p class="text-meta text-text-muted">
        {type === "url" ? "Currently serving at" : "Listening on"} <code>{active ?? fallback}</code>
      </p>
    {/if}
    {#if insecure}<Notice tone="warning">HTTP sends passwords and session cookies without encryption.</Notice>{/if}
    {#if pending}
      <Notice tone="warning">Restart Trakkin to use <code>{value ?? fallback}</code>.</Notice>
    {:else if saved && !changed}
      <Notice tone="success">Saved. No restart needed.</Notice>
    {/if}
    {#if error}<Notice>{error}</Notice>{/if}
    {#if !managed && (changed || saving)}
      <SaveActions
        {busy}
        {saving}
        oncancel={() => {
          draft = value ?? "";
          error = "";
        }}
      />
    {/if}
  </form>
</SettingRow>
