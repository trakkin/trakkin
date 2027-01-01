<script lang="ts">
import Archive from "@lucide/svelte/icons/archive";
import Database from "@lucide/svelte/icons/database";
import Download from "@lucide/svelte/icons/download";
import Network from "@lucide/svelte/icons/network";
import { LoadingState, PageSection, TextInput, UnavailableState } from "@trakkin/svelte";
import { onDestroy, onMount, tick } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  getInstanceSettings,
  updateInstanceSettings,
  type InstanceSettings,
  type SettingChange,
  type UpdateInstanceSettings,
} from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { administration } from "#/lib/components/layout/navigation.ts";
import SectionFrame from "#/lib/components/layout/SectionFrame.svelte";
import Authentication from "#/routes/admin/configuration/Authentication.svelte";
import NetworkSetting from "#/routes/admin/configuration/NetworkSetting.svelte";
import OptionsForm from "#/routes/admin/configuration/OptionsForm.svelte";
import SettingGrid from "#/routes/admin/configuration/SettingGrid.svelte";
import SettingRow from "#/routes/admin/configuration/SettingRow.svelte";

const request = latestRequest();
let settings = $state<InstanceSettings>();
let busy = $state(false);
let revision = $state(0);
let error = $state("");

onMount(() => void load());

onDestroy(request.cancel);

async function load() {
  const signal = request.start();
  busy = true;
  error = "";
  try {
    const loaded = await getInstanceSettings({ signal });
    if (signal.aborted) return;
    settings = loaded;
    revision++;
    await tick();
    if (location.hash) document.getElementById(location.hash.slice(1))?.scrollIntoView();
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't load configuration.");
  } finally {
    if (!signal.aborted) busy = false;
  }
}

async function save(input: UpdateInstanceSettings) {
  busy = true;
  try {
    settings = await updateInstanceSettings(input);
    return settings;
  } finally {
    busy = false;
  }
}

async function saveOptions(options: SettingChange[]) {
  await save({ options });
}
</script>

<SectionFrame
  section={administration}
  refresh={{ label: "Refresh configuration", loading: busy, onclick: load }}
>
  {#if error}
    <UnavailableState
      title="Configuration unavailable"
      description={error}
      onretry={load}
    />
  {:else if !settings}
    <LoadingState label="Loading configuration&hellip;" />
  {:else}
    {#key revision}
      <div class="page-gutter @container min-h-0 flex-1 space-y-(--section-gap) overflow-y-auto py-(--section-gap)">
        <PageSection
          title="Network"
          icon={Network}
          id="network"
        >
          <SettingGrid>
            <NetworkSetting
              label="Public URL"
              type="url"
              variable="TRAKKIN_APP_PUBLIC_URL"
              managed={settings.publicUrlManaged}
              required={settings.publicUrlRequired}
              active={settings.activePublicUrl}
              value={settings.publicUrl}
              fallback={location.origin}
              {busy}
              onsave={async (publicUrl) => (await save({ publicUrl })).publicUrl}
              description={`Include the full path, for example https://example.com/trakkin. ${settings.publicUrlRequired ? "OpenID Connect requires this URL." : "Leave blank to serve Trakkin at the root."} Changes take effect after a restart.`}
            />
            <NetworkSetting
              label="Bind address and port"
              variable="TRAKKIN_APP_BIND"
              managed={settings.bindAddressManaged}
              active={settings.activeBindAddress}
              value={settings.bindAddress}
              fallback={settings.defaultBindAddress}
              {busy}
              onsave={async (bindAddress) => (await save({ bindAddress })).bindAddress}
              description="The IP address and port Trakkin listens on after a restart. Use 127.0.0.1 for local access or 0.0.0.0 for all IPv4 interfaces."
            />
          </SettingGrid>
        </PageSection>
        <Authentication
          {settings}
          {busy}
          onsave={saveOptions}
        />
        <PageSection
          title="Database"
          icon={Database}
          id="database"
        >
          <SettingGrid>
            <SettingRow
              label="PostgreSQL"
              variable="TRAKKIN_APP_DATABASE_URL"
              managed={!settings.embedded}
              disabledReason="Change via environment"
              description="Set a connection URL and restart Trakkin to use external PostgreSQL. Leave it unset to use embedded PostgreSQL. Switching databases won't move your data."
            >
              <TextInput
                disabled
                aria-label="PostgreSQL"
                value={settings.embedded ? "" : "External"}
                placeholder="Embedded"
              />
            </SettingRow>
          </SettingGrid>
        </PageSection>
        <PageSection
          title="Catalog recovery"
          icon={Archive}
          id="catalog-recovery"
        >
          <OptionsForm
            options={settings.options}
            {busy}
            onsave={saveOptions}
            fields={[
              {
                key: "RECOVERY_RETENTION_DAYS",
                label: "History to keep in days",
                description:
                  "Keep recoverable entry versions and library checkpoints for at least this many days. The default is 30.",
              },
            ]}
          />
        </PageSection>
        <PageSection
          title="Updates"
          icon={Download}
          id="updates"
        >
          <OptionsForm
            options={settings.options}
            {busy}
            onsave={saveOptions}
            fields={[
              {
                key: "UPDATE_CHECKS_ENABLED",
                label: "Check for Trakkin updates",
                toggle: true,
                description:
                  "Notify administrators when a new version is available. Updates aren't installed automatically.",
              },
              {
                key: "UPDATE_CHECK_INTERVAL",
                label: "Check interval",
                description: "Enter a duration of at least one minute, such as 1h or 7d.",
              },
            ]}
          />
        </PageSection>
      </div>
    {/key}
  {/if}
</SectionFrame>
