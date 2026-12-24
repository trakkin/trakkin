<script lang="ts">
import RotateCcw from "@lucide/svelte/icons/rotate-ccw";
import { IconButton, Notice, Switch, TextInput } from "@trakkin/svelte";
import type { Snippet } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import type { Setting, SettingChange } from "#/lib/api/generated/client.ts";
import { setting } from "#/routes/admin/configuration/options.ts";
import SaveActions from "#/routes/admin/configuration/SaveActions.svelte";
import SettingGrid from "#/routes/admin/configuration/SettingGrid.svelte";
import SettingRow from "#/routes/admin/configuration/SettingRow.svelte";

type Field = {
  key: string;
  label: string;
  description: string;
  toggle?: boolean;
  disabledReason?: string;
  placeholder?: string;
  warning?: (value: string) => string | undefined;
};

type Props = {
  children?: Snippet;
  options: Setting[];
  fields: Field[];
  busy: boolean;
  onsave: (changes: SettingChange[]) => Promise<void>;
  dirty?: boolean;
};

let { children, options, fields, busy, onsave, dirty = $bindable(false) }: Props = $props();
let drafts = $state<Record<string, string>>({});
let saved = $state(false);
let saving = $state(false);
let error = $state("");

const rows = $derived(
  fields.map((field) => {
    const option = setting(options, field.key);
    const initial = option.source === "default" && !field.toggle ? "" : option.value;
    return { ...field, ...option, initial, draft: drafts[option.variable] ?? initial };
  }),
);
const changes = $derived(
  rows
    .filter((row) => row.initial !== row.draft)
    .map(({ variable, draft }) => ({ variable, value: draft.trim() || null })),
);
$effect(() => {
  dirty = changes.length > 0;
});

function edit(variable: string, value: string) {
  drafts[variable] = value;
  error = "";
  saved = false;
}

async function save(event: SubmitEvent) {
  event.preventDefault();
  if (busy || !changes.length) return;
  saving = true;
  saved = false;
  error = "";
  try {
    await onsave(changes);
    drafts = {};
    saved = true;
  } catch (cause) {
    error = getErrorMessage(cause, "Could not save configuration.");
  } finally {
    saving = false;
  }
}
</script>

<form
  onsubmit={save}
  class="space-y-3"
>
  <SettingGrid>
    {@render children?.()}
    {#each rows as row (row.variable)}
      {const managed = $derived(row.source === "environment")}
      {const disabled = $derived(busy || managed || !!row.disabledReason)}
      {const effective = $derived(row.draft || row.defaultValue)}
      <SettingRow
        label={row.label}
        variable={row.variable}
        {managed}
        disabledReason={row.disabledReason}
        warning={row.warning?.(effective)}
        description={row.description}
      >
        <div class="flex min-h-(--control-height) items-center gap-2">
          {#if row.toggle}
            <Switch
              aria-label={row.label}
              checked={effective === "true"}
              {disabled}
              onCheckedChange={(checked) => edit(row.variable, String(checked))}
            />
          {:else}
            <TextInput
              aria-label={row.label}
              value={row.draft}
              placeholder={row.defaultValue || row.placeholder}
              {disabled}
              autocomplete="off"
              spellcheck={false}
              oninput={(event) => edit(row.variable, event.currentTarget.value)}
            />
          {/if}
          {#if row.source === "application" && !row.disabledReason && row.draft === row.initial}
            <IconButton
              icon={RotateCcw}
              size="sm"
              variant="ghost"
              label={`Reset ${row.label} to default`}
              disabled={busy}
              onclick={() => edit(row.variable, row.toggle ? row.defaultValue : "")}
            />
          {/if}
        </div>
      </SettingRow>
    {/each}
  </SettingGrid>
  {#if error}<Notice>{error}</Notice>{:else if saved}<Notice tone="success">Configuration saved.</Notice>{/if}
  {#if changes.length || saving}
    <SaveActions
      {busy}
      {saving}
      oncancel={() => {
        drafts = {};
        error = "";
      }}
    />
  {/if}
</form>
