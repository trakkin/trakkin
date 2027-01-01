<script lang="ts">
import { resolve } from "$app/paths";
import { page } from "$app/state";
import { AlertDialog, Button, CopyButton, Notice, TextInput } from "@trakkin/svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { connectOidc, disconnectOidc, type SignInSettings } from "#/lib/api/generated/client.ts";
import { oidcCallbackUrl } from "#/lib/api/paths.ts";
import SaveActions from "#/routes/admin/configuration/SaveActions.svelte";
import SettingGrid from "#/routes/admin/configuration/SettingGrid.svelte";
import SettingRow from "#/routes/admin/configuration/SettingRow.svelte";

type Props = { settings: SignInSettings; canDisconnect: boolean };

let { settings, canDisconnect }: Props = $props();

let issuer = $derived(settings.issuer ?? "");
let clientId = $derived(settings.clientId ?? "");
let clientSecret = $state("");
let clearSecret = $state(false);
let busy = $state(false);
let confirming = $state(false);
let error = $state(
  page.url.searchParams.get("signin") === "failed"
    ? "Couldn't verify your sign-in. Your settings haven't changed."
    : "",
);
let disconnectError = $state("");
const callback = oidcCallbackUrl();
const changed = $derived(issuer !== (settings.issuer ?? "") || clientId !== (settings.clientId ?? ""));
const savedSecret = $derived(settings.hasSecret && !changed);
const removingSecret = $derived(clearSecret && savedSecret && !clientSecret);
const dirty = $derived(changed || !!clientSecret || removingSecret);
const disabled = $derived(settings.managed || busy);

function reset() {
  issuer = settings.issuer ?? "";
  clientId = settings.clientId ?? "";
  clientSecret = error = "";
  clearSecret = false;
}

async function verify(event: SubmitEvent) {
  event.preventDefault();
  if (disabled || !dirty) return;
  busy = true;
  error = "";
  try {
    const result = await connectOidc({
      issuer,
      clientId,
      clientSecret: removingSecret ? "" : clientSecret || undefined,
    });
    clientSecret = "";
    location.assign(result.url);
  } catch (cause) {
    error = getErrorMessage(cause, "Couldn't reach your identity provider.");
    busy = false;
  }
}

async function disconnect() {
  busy = true;
  disconnectError = "";
  try {
    await disconnectOidc();
    location.reload();
  } catch (cause) {
    disconnectError = getErrorMessage(cause, "Couldn't disconnect your provider.");
    busy = false;
  }
}
</script>

<form
  class="space-y-3"
  onsubmit={verify}
>
  <SettingGrid>
    <SettingRow
      label="Issuer URL"
      variable="TRAKKIN_APP_OIDC_ISSUER"
      managed={settings.managed}
    >
      <TextInput
        aria-label="Issuer URL"
        type="url"
        placeholder="https://id.example.com"
        {disabled}
        required
        spellcheck={false}
        autocapitalize="none"
        bind:value={issuer}
      />
    </SettingRow>
    <SettingRow
      label="Client ID"
      variable="TRAKKIN_APP_OIDC_CLIENT_ID"
      managed={settings.managed}
    >
      <TextInput
        aria-label="Client ID"
        {disabled}
        required
        spellcheck={false}
        autocomplete="off"
        bind:value={clientId}
      />
    </SettingRow>
    <SettingRow
      label="Client secret"
      variable="TRAKKIN_APP_OIDC_CLIENT_SECRET"
      managed={settings.managed}
      description="Leave blank for a public client. If you change the issuer or client ID, enter the new secret here."
    >
      <div class="flex items-center gap-2">
        <TextInput
          type="password"
          aria-label="Client secret"
          disabled={disabled || removingSecret}
          placeholder={savedSecret && !removingSecret ? "Secret configured" : "Optional"}
          autocomplete="off"
          bind:value={clientSecret}
        />
        {#if savedSecret && !settings.managed && !clientSecret}
          <Button
            size="sm"
            disabled={busy}
            onclick={() => (clearSecret = !clearSecret)}
          >
            {clearSecret ? "Undo" : "Remove secret"}
          </Button>
        {/if}
      </div>
    </SettingRow>
    <SettingRow
      label="Callback URL"
      description="Register this address as a redirect URI with your identity provider."
    >
      <div class="flex items-center gap-2">
        <TextInput
          aria-label="Callback URL"
          readonly
          value={callback}
        />
        <CopyButton
          iconOnly
          label="Copy callback URL"
          value={callback}
        />
      </div>
    </SettingRow>
  </SettingGrid>
  {#if error}<Notice>{error}</Notice>{/if}
  {#if !settings.managed}
    {#if dirty}
      <SaveActions
        {busy}
        saving={busy}
        label="Verify and save"
        oncancel={reset}
      >
        {#if settings.issuer}
          <p class="mr-auto min-w-0 text-meta text-text-muted">Saving signs out other sessions using this provider.</p>
        {/if}
      </SaveActions>
    {:else if settings.issuer}
      {#if canDisconnect}
        <div class="flex justify-end">
          <Button
            size="sm"
            onclick={() => {
              disconnectError = "";
              confirming = true;
            }}
          >
            Disconnect
          </Button>
        </div>
      {:else}
        <p class="text-meta text-text-muted">
          {#if !settings.hasPassword}
            <a
              class="text-accent hover:underline"
              href={resolve("admin/users")}
            >
              Add a password in Users
            </a>
            before disconnecting.
          {:else}
            Enable password sign-in before disconnecting.
          {/if}
        </p>
      {/if}
    {/if}
  {/if}
</form>

<AlertDialog.Root bind:open={confirming}>
  <AlertDialog.Confirm
    title="Disconnect identity provider?"
    variant="danger"
    confirmLabel="Disconnect"
    {busy}
    error={disconnectError}
    onconfirm={disconnect}
  >
    Everyone signed in through this provider will be signed out. They'll need a password to sign back in.
  </AlertDialog.Confirm>
</AlertDialog.Root>
