<script lang="ts">
import { getErrorMessage } from "$/lib/api/client";
import {
  instanceSettings,
  updateInstanceSettings,
  type InstanceSettings,
  type SettingChange,
} from "$/lib/api/generated/client";
import AdminFrame from "$/routes/admin/AdminFrame.svelte";
import Authentication from "$/routes/admin/configuration/Authentication.svelte";
import { LoadingState, UnavailableState } from "@trakkin/svelte";
import { onMount, tick } from "svelte";

let settings = $state<InstanceSettings>();
let busy = $state(false);
let revision = $state(0);
let error = $state("");

async function load() {
  busy = true;
  error = "";
  try {
    settings = await instanceSettings();
    revision++;
    await tick();
    if (location.hash) document.getElementById(location.hash.slice(1))?.scrollIntoView();
  } catch (cause) {
    error = getErrorMessage(cause, "Could not load configuration.");
  } finally {
    busy = false;
  }
}

async function save(options: SettingChange[]) {
  busy = true;
  try {
    settings = await updateInstanceSettings({ options });
  } finally {
    busy = false;
  }
}

onMount(() => void load());
</script>

<AdminFrame refresh={{ label: "Refresh configuration", busy, onclick: load }}>
  {#if error}<UnavailableState
      title="Configuration unavailable"
      message={error}
      retry={load}
    />
  {:else if !settings}<LoadingState label="Loading configuration&hellip;" />
  {:else}
    {#key revision}
      <div class="page-gutter @container min-h-0 flex-1 space-y-7 overflow-y-auto py-4 sm:py-5">
        <Authentication
          {settings}
          {busy}
          onsave={save}
        />
      </div>
    {/key}
  {/if}
</AdminFrame>
