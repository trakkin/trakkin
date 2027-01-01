<script lang="ts">
import Clock from "@lucide/svelte/icons/clock";
import LockKeyhole from "@lucide/svelte/icons/lock-keyhole";
import ShieldCheck from "@lucide/svelte/icons/shield-check";
import { LoadingState, Notice, Switch, UnavailableState } from "@trakkin/svelte";
import { onDestroy, onMount } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { signInSettings, type SignInSettings } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { session } from "#/lib/state/session.ts";
import AdminSection from "#/routes/admin/AdminSection.svelte";
import OpenIdConnect from "#/routes/admin/configuration/OpenIdConnect.svelte";
import { setting, type SectionProps } from "#/routes/admin/configuration/options.ts";
import OptionsForm from "#/routes/admin/configuration/OptionsForm.svelte";
import SettingGrid from "#/routes/admin/configuration/SettingGrid.svelte";
import SettingRow from "#/routes/admin/configuration/SettingRow.svelte";

let { settings, busy, onsave }: SectionProps = $props();

const request = latestRequest();
let methods = $state<SignInSettings>();
let error = $state("");
const passwords = $derived(setting(settings.options, "PASSWORD_ENABLED").value === "true");

onMount(() => {
  if (!$session?.authenticationDisabled) void load();
});

onDestroy(request.cancel);

async function load() {
  const signal = request.start();
  error = "";
  try {
    const loaded = await signInSettings({ signal });
    if (!signal.aborted) methods = loaded;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't load sign-in methods.");
  }
}
</script>

{#snippet access()}
  <SettingRow
    label="Require sign-in"
    variable="TRAKKIN_APP_AUTH_ENABLED"
    managed={settings.authManaged}
    disabledReason="Change via environment"
    description="Set this variable to true to require sign-in or false to give everyone administrator access. Restart Trakkin to apply the change."
  >
    <Switch
      aria-label="Require sign-in"
      checked={!$session?.authenticationDisabled}
      disabled
    />
  </SettingRow>
{/snippet}

<AdminSection
  title="Authentication"
  icon={LockKeyhole}
  id="authentication"
>
  {#if $session?.authenticationDisabled}
    <SettingGrid>{@render access()}</SettingGrid>
    <Notice tone="warning">Anyone who can reach this server has administrator access.</Notice>
  {:else if error}<UnavailableState
      title="Sign-in settings unavailable"
      description={error}
      onretry={load}
    />
  {:else if !methods}<LoadingState label="Loading sign-in methods&hellip;" />
  {:else}
    <OptionsForm
      options={settings.options}
      {busy}
      {onsave}
      fields={[
        {
          key: "PASSWORD_ENABLED",
          label: "Password sign-in",
          toggle: true,
          disabledReason: !methods.ownerLinked && passwords ? "Your only sign-in method" : undefined,
          description:
            "To turn off passwords, first link your administrator account to OpenID Connect. Anyone who signs in only with a password will lose access.",
        },
      ]}
    >
      {@render access()}
    </OptionsForm>
  {/if}
</AdminSection>
{#if methods && !$session?.authenticationDisabled}
  <AdminSection
    title="OpenID Connect"
    icon={ShieldCheck}
    id="oidc"
  >
    <OpenIdConnect
      settings={methods}
      canDisconnect={methods.hasPassword && passwords}
    />
    <OptionsForm
      options={settings.options}
      {busy}
      {onsave}
      fields={[
        {
          key: "OIDC_ALLOW_REGISTRATION",
          label: "Automatic registration",
          toggle: true,
          description: "Create an account when someone first signs in with OpenID Connect.",
        },
      ]}
    />
  </AdminSection>
  <AdminSection
    title="Sessions"
    icon={Clock}
    id="sessions"
  >
    <OptionsForm
      options={settings.options}
      {busy}
      {onsave}
      fields={[
        {
          key: "SESSION_LIFETIME",
          label: "Session lifetime",
          description:
            "How long a new session lasts, even while you're active. Enter a duration like 24h or 30d, or never.",
        },
        {
          key: "IDLE_TIMEOUT",
          label: "Idle timeout",
          description:
            "Sign out after a period of inactivity, such as 15m or 2h. Leave blank or enter never for no idle timeout (the default).",
        },
      ]}
    />
  </AdminSection>
{/if}
