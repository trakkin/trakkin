<script lang="ts">
import { Checkbox, Field, Select, Switch } from "@trakkin/svelte";
import type { providerReleaseWorkflow } from "#/routes/integrations/providers/provider-release-workflow.svelte.ts";

type Props = {
  release: ReturnType<typeof providerReleaseWorkflow>;
  class?: string;
  disabled?: boolean;
};

let { release, class: className, disabled = false }: Props = $props();

const versions = $derived(release.versions.map((version) => ({ value: version, label: version })));
const pinned = $derived(release.policy === "pinned");
const automatic = $derived(release.policy === "automatic");
const hintId = $props.id();
</script>

<fieldset
  {disabled}
  aria-label="Release settings"
  class={["@container min-w-0", className]}
>
  <div class="grid gap-3 @md:grid-cols-2">
    <div class="grid min-w-0 content-start gap-2">
      <Field label="Version">
        <Select
          ariaLabel="Version"
          disabled={!versions.length}
          items={versions}
          onValueChange={release.selectVersion}
          value={release.version}
        />
      </Field>
      {#if !release.installed}
        <label
          class="control-group min-h-4 cursor-pointer text-meta text-text-secondary has-disabled:cursor-not-allowed"
        >
          <Checkbox
            title="Pin this version and digest"
            disabled={!release.inspection}
            checked={pinned}
            onCheckedChange={(checked) => (release.policy = checked ? "pinned" : "manual")}
          />
          Pin this version and digest
        </label>
      {/if}
    </div>
    {#if release.installed}
      {#if !release.newer && release.version !== release.installed.version}
        <p class="text-meta text-text-muted @md:self-end">
          Switching to an older version turns off automatic updates. It doesn't undo changes to your accounts.
        </p>
      {/if}
    {:else}
      <div class="grid min-w-0 content-start gap-2">
        <Field label="Update policy">
          <span
            class="control-group control-size cursor-pointer justify-between rounded-control bg-surface-raised px-2.5 ring-1 ring-border-subtle ring-inset hover:ring-border-strong has-disabled:cursor-not-allowed"
          >
            Automatic verified updates
            <Switch
              size="md"
              aria-label="Automatic verified updates"
              aria-describedby={hintId}
              checked={automatic}
              disabled={!release.verified || pinned}
              onCheckedChange={(checked) => (release.policy = checked ? "automatic" : "manual")}
            />
          </span>
        </Field>
        <p
          id={hintId}
          class="text-meta text-text-muted"
        >
          {#if release.loading}Checking publisher&hellip;
          {:else if !release.inspection}Release not available.
          {:else if pinned}Unpin to allow updates.
          {:else if !release.verified}Requires a verified publisher.
          {:else if automatic}Verified releases install automatically.
          {:else}Review each update before installing.{/if}
        </p>
      </div>
    {/if}
  </div>
</fieldset>
