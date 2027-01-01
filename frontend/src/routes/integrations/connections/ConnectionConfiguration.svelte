<script lang="ts">
import SlidersHorizontal from "@lucide/svelte/icons/sliders-horizontal";
import { SectionHeading } from "@trakkin/svelte";
import type { ConnectionInspection } from "#/lib/api/generated/client.ts";
import SectionSaveActions from "#/lib/components/SectionSaveActions.svelte";
import type { ConnectionSettingsState } from "#/routes/integrations/connections/connection-settings.svelte.ts";
import SchemaFields from "#/routes/integrations/connections/SchemaFields.svelte";

type Props = { settings: ConnectionSettingsState; inspection: ConnectionInspection };

let { settings, inspection }: Props = $props();
</script>

<section
  aria-label="Configuration"
  class="page-gutter space-y-2 border-t border-border-subtle py-3"
>
  <SectionHeading
    level={3}
    icon={SlidersHorizontal}
    class="min-h-7"
  >
    Configuration
    {#snippet actions()}
      {#if !settings.signInPending}
        <SectionSaveActions
          label="configuration"
          dirty={settings.dirty}
          saved={settings.saved}
          busy={settings.busy}
          disabled={settings.auth.busy || settings.loading}
          oncancel={settings.reset}
          onsave={settings.save}
        />
      {/if}
    {/snippet}
  </SectionHeading>
  <SchemaFields
    drafts={settings.drafts}
    fields={inspection.fields}
    missing={settings.missing}
    onupdate={settings.update}
    savedSecrets={inspection.configuredSecretKeys}
  />
</section>
