<script lang="ts">
import ShieldCheck from "@lucide/svelte/icons/shield-check";
import { Button, Checkbox, Field, TextInput } from "@trakkin/svelte";
import type { ProviderPublisher, TrustProviderSourceRequest } from "#/lib/api/generated/client.ts";
import SourceChecks from "#/routes/integrations/providers/SourceChecks.svelte";
import SourcePublisher from "#/routes/integrations/providers/SourcePublisher.svelte";

type Props = {
  open: boolean;
  pending: boolean;
  oncancel: () => void;
  onerror: (message: string) => void;
  onsave: (input: TrustProviderSourceRequest) => Promise<boolean>;
};

let { open, pending, oncancel, onerror, onsave }: Props = $props();

const defaultChecks = { enabled: true, intervalMinutes: 360 };
let checks = $state(defaultChecks);
let input = $state<HTMLInputElement>();
let repositoryUrl = $state("");
let trustConfirmed = $state(false);
let publisher = $state<ProviderPublisher | null>(null);

$effect(() => {
  if (open) input?.focus();
});

function resetTrust() {
  trustConfirmed = false;
}

async function addSource(browseOnly = false) {
  if (pending) return;
  let signer: ProviderPublisher | undefined;
  if (publisher?.method === "keyless") {
    const issuer = publisher.issuer.trim();
    const identities = publisher.identities.map((identity) => identity.trim()).filter(Boolean);
    if (!issuer || !identities.length) return onerror("Enter the OIDC issuer and at least one certificate identity.");
    if (identities.length > 4 || new Set(identities).size !== identities.length) {
      return onerror("Enter up to four distinct certificate identities.");
    }
    signer = { method: "keyless", issuer, identities };
  } else if (publisher?.method === "publicKey") {
    const pem = publisher.pem.trim();
    if (!pem) return onerror("Enter the publisher's public key.");
    signer = { method: "publicKey", pem };
  }
  if (!input?.form?.reportValidity()) return;
  if (!browseOnly && !trustConfirmed) {
    onerror("Confirm that Trakkin can run code from this source.");
    return;
  }
  const saved = await onsave({
    repositoryUrl: repositoryUrl.trim(),
    checks,
    trustExecution: !browseOnly,
    publisher: signer,
  });
  if (saved) {
    repositoryUrl = "";
    checks = defaultChecks;
    publisher = null;
    trustConfirmed = false;
  }
}
</script>

{#if open}
  <form
    class="grid gap-3 border-b border-border-strong bg-surface-raised/20 px-4 py-3 sm:px-6"
    id="provider-source-form"
    onsubmit={(event) => {
      event.preventDefault();
      void addSource();
    }}
  >
    <Field
      label="OCI repository URL"
      for="provider-source-url"
    >
      <TextInput
        id="provider-source-url"
        disabled={pending}
        placeholder="http://127.0.0.1:5000/trakkin/trakkin-providers"
        required
        spellcheck={false}
        type="url"
        bind:value={repositoryUrl}
        bind:ref={input}
        oninput={resetTrust}
      />
    </Field>
    <SourcePublisher
      bind:publisher
      onedit={resetTrust}
      disabled={pending}
    />
    <SourceChecks
      bind:checks
      disabled={pending}
    />
    <p class="text-meta text-text-secondary">
      Providers can run code on this server, access the network and use credentials for their connections.
    </p>
    <div class="flex items-start gap-2 text-text-secondary">
      <Checkbox
        id="provider-source-confirmation"
        title="Allow Trakkin to run code from this source"
        bind:checked={trustConfirmed}
        disabled={pending}
      />
      <label
        class="text-label leading-5 text-text-secondary"
        for="provider-source-confirmation"
      >
        I trust this source and allow Trakkin to run its providers.
      </label>
    </div>
    <div class="flex justify-end gap-2">
      <Button
        onclick={oncancel}
        size="sm"
        variant="ghost"
        disabled={pending}
      >
        Cancel
      </Button>
      <Button
        size="sm"
        type="button"
        variant="secondary"
        disabled={pending || !repositoryUrl.trim()}
        onclick={() => addSource(true)}
      >
        Browse only
      </Button>
      <Button
        disabled={!repositoryUrl.trim() || !trustConfirmed}
        loading={pending}
        icon={ShieldCheck}
        type="submit"
        variant="primary"
        size="sm"
      >
        Trust source
      </Button>
    </div>
  </form>
{/if}
