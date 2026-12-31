<script lang="ts">
import Plus from "@lucide/svelte/icons/plus";
import Save from "@lucide/svelte/icons/save";
import { Button, Dialog, Disclosure, Field, Notice, Switch, TextInput } from "@trakkin/svelte";
import { tick, untrack } from "svelte";
import { ApiRequestError, getErrorMessage } from "#/lib/api/client.ts";
import type {
  MappingSourceResponse as MappingSource,
  SaveMappingSourceRequest as SaveMappingSourceInput,
} from "#/lib/api/generated/client.ts";

type Props = {
  open: boolean;
  source?: MappingSource;
  fingerprint: string;
  onsave: (input: SaveMappingSourceInput, id?: string) => Promise<void>;
  onreload: () => Promise<string | undefined>;
  onrestorefocus: (event: Event) => void;
};

let { open = $bindable(false), source, fingerprint, onsave, onreload, onrestorefocus }: Props = $props();

let name = $state("");
let url = $state("");
let branch = $state("main");
let automatic = $state(true);
let intervalMinutes = $state<number>();
let enabled = $state(true);
let advanced = $state(false);
let saving = $state(false);
let error = $state("");
let expectedFingerprint = "";
let sourceId: string | undefined;
let suggestedName = "";

$effect(() => {
  if (!open) return;
  untrack(() => {
    sourceId = source?.id;
    expectedFingerprint = fingerprint;
    name = source?.displayName ?? "";
    url = source?.url ?? "";
    branch = source?.branch ?? "main";
    automatic = !source || !!source.intervalMinutes;
    intervalMinutes = source?.intervalMinutes ?? 360;
    enabled = source?.enabled ?? true;
    advanced = !!source;
    saving = false;
    error = "";
    suggestedName = "";
  });
});

function suggestName(): void {
  if (sourceId || (name.trim() && name !== suggestedName)) return;
  try {
    const repository = new URL(url).pathname.split("/").filter(Boolean).at(-1);
    suggestedName = repository
      ? decodeURIComponent(repository)
          .replace(/\.git$/, "")
          .slice(0, 128)
      : "";
    name = suggestedName;
  } catch {
    return;
  }
}

async function save(event: SubmitEvent): Promise<void> {
  event.preventDefault();
  if (saving || !expectedFingerprint) return;
  const form = event.currentTarget as HTMLFormElement;
  if (!form.checkValidity() || !branch.trim()) {
    advanced = true;
    await tick();
    if (!branch.trim()) {
      error = "Enter a branch name.";
      document.getElementById("source-branch")?.focus();
    } else form.reportValidity();
    return;
  }
  const interval = automatic ? intervalMinutes : null;
  if (!name.trim() || interval === undefined) return;
  saving = true;
  error = "";
  try {
    await onsave(
      {
        expectedFingerprint,
        displayName: name.trim(),
        url: url.trim(),
        branch: branch.trim(),
        intervalMinutes: interval,
        enabled,
      },
      sourceId,
    );
    open = false;
  } catch (cause) {
    error = getErrorMessage(cause, "The mapping source could not be saved");
    if (cause instanceof ApiRequestError && cause.code === "mappings_changed") {
      const refreshed = await onreload();
      if (refreshed) expectedFingerprint = refreshed;
    }
  } finally {
    saving = false;
  }
}
</script>

<Dialog.Root bind:open>
  <Dialog.Drawer
    escapeKeydownBehavior={saving ? "ignore" : "close"}
    interactOutsideBehavior={saving ? "ignore" : "close"}
    onOpenAutoFocus={(event) => {
      event.preventDefault();
      document.getElementById("source-url")?.focus();
    }}
    onCloseAutoFocus={onrestorefocus}
  >
    <form
      class="flex h-full min-h-0 flex-col"
      novalidate
      onsubmit={save}
    >
      <Dialog.Header
        title={source ? "Edit mapping source" : "Add mapping source"}
        closeLabel="Close source editor"
        disabled={saving}
        onclose={() => (open = false)}
      />
      <Dialog.Description class="sr-only">Mapping repository configuration</Dialog.Description>
      <Dialog.Body class="space-y-5">
        <Field
          label="Git repository URL"
          for="source-url"
        >
          <TextInput
            class="w-full"
            id="source-url"
            maxlength={2048}
            required
            type="url"
            autocomplete="url"
            placeholder="https://github.com/owner/mappings.git"
            disabled={saving}
            onchange={suggestName}
            bind:value={url}
          />
        </Field>
        <Field
          label="Name"
          for="source-name"
        >
          <TextInput
            class="w-full"
            id="source-name"
            maxlength={128}
            disabled={saving}
            required
            bind:value={name}
          />
        </Field>
        <div class="flex items-center justify-between gap-3 border-y border-border-subtle py-4">
          <label
            class="text-label text-text-secondary"
            for="source-enabled"
          >
            Use mappings
          </label>
          <Switch
            id="source-enabled"
            title="Use mappings from this source"
            disabled={saving}
            bind:checked={enabled}
          />
        </div>
        <Disclosure
          label="Advanced settings"
          bind:open={advanced}
        >
          <div class="mt-4 space-y-4 border-l border-border-subtle pl-4">
            <Field
              label="Branch"
              for="source-branch"
            >
              <TextInput
                class="w-full font-mono"
                id="source-branch"
                maxlength={128}
                disabled={saving}
                required
                spellcheck={false}
                bind:value={branch}
              />
            </Field>
            <div class="flex items-center gap-2 text-label">
              <Switch
                id="source-checks"
                disabled={saving}
                bind:checked={automatic}
              />
              <label for="source-checks">Automatic update checks</label>
            </div>
            <Field
              label="Check interval (minutes)"
              for="source-interval"
            >
              <TextInput
                class="w-full"
                id="source-interval"
                max={10080}
                min={1}
                required
                disabled={saving || !automatic}
                step={1}
                type="number"
                bind:value={intervalMinutes}
              />
            </Field>
          </div>
        </Disclosure>
        {#if error}<Notice>{error}</Notice>{/if}
      </Dialog.Body>
      <Dialog.Footer>
        <Button
          disabled={saving}
          onclick={() => (open = false)}
          variant="ghost"
        >
          Cancel
        </Button>
        <Button
          loading={saving}
          disabled={!name.trim() || !url.trim()}
          type="submit"
          variant="primary"
          icon={source ? Save : Plus}
        >
          {source ? "Save changes" : "Add source"}
        </Button>
      </Dialog.Footer>
    </form>
  </Dialog.Drawer>
</Dialog.Root>
