<script lang="ts">
import { Button, CopyButton, Field, Notice, TextInput } from "@trakkin/svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import type { LoginRedirect, OidcClient } from "#/lib/api/generated/client.ts";
import { oidcCallbackUrl } from "#/lib/api/paths.ts";

type Props = {
  managed?: boolean;
  onconnect: (client: OidcClient) => Promise<LoginRedirect>;
  onback: () => void;
};

let { managed = false, onconnect, onback }: Props = $props();

let issuer = $state("");
let clientId = $state("");
let clientSecret = $state("");
let busy = $state(false);
let error = $state("");
const callback = oidcCallbackUrl();

async function submit(event: SubmitEvent) {
  event.preventDefault();
  if (busy) return;
  busy = true;
  error = "";
  try {
    const redirect = await onconnect({ issuer, clientId, clientSecret: clientSecret || undefined });
    clientSecret = "";
    location.assign(redirect.url);
  } catch (cause) {
    error = getErrorMessage(cause, "Couldn't reach your identity provider.");
    busy = false;
  }
}
</script>

<form
  class="space-y-4"
  onsubmit={submit}
>
  {#if !managed}
    <div class="space-y-1.5">
      <p class="text-label text-text-secondary">Register this callback URL with your identity provider.</p>
      <div class="control-group rounded-control border border-border-subtle bg-surface-raised py-1 pl-3 pr-1">
        <code class="min-w-0 flex-1 select-all text-meta wrap-anywhere">{callback}</code>
        <CopyButton
          iconOnly
          label="Copy callback URL"
          value={callback}
        />
      </div>
    </div>
    <Field label="Issuer URL">
      <TextInput
        type="url"
        placeholder="https://id.example.com"
        spellcheck={false}
        autocapitalize="none"
        bind:value={issuer}
        required
        disabled={busy}
      />
    </Field>
    <Field label="Client ID">
      <TextInput
        bind:value={clientId}
        spellcheck={false}
        autocapitalize="none"
        required
        disabled={busy}
      />
    </Field>
    <Field
      label="Client secret"
      description="Leave blank for a public client."
    >
      {#snippet children(hint)}
        <TextInput
          type="password"
          bind:value={clientSecret}
          autocomplete="off"
          aria-describedby={hint}
          disabled={busy}
        />
      {/snippet}
    </Field>
  {/if}
  <p class="text-label text-text-muted">Sign in with the account you want to use as administrator.</p>
  {#if error}<Notice>{error}</Notice>{/if}
  <div class="flex justify-between gap-2 pt-1">
    <Button
      variant="ghost"
      onclick={onback}
      disabled={busy}
    >
      Back
    </Button>
    <Button
      type="submit"
      variant="primary"
      loading={busy}
    >
      Continue to sign in
    </Button>
  </div>
</form>
