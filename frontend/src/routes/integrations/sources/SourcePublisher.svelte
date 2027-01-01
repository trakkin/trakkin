<script lang="ts">
import { Field, Select, Textarea, TextInput } from "@trakkin/svelte";
import type { ProviderPublisher } from "#/lib/api/generated/client.ts";

type Props = { publisher: ProviderPublisher | null; disabled: boolean; onedit: () => void };

let { publisher = $bindable(), disabled, onedit }: Props = $props();

const methods = [
  { value: "manual", label: "Manual digest approval" },
  { value: "keyless", label: "Sigstore identity" },
  { value: "public_key", label: "Public key (PEM)" },
];

function selectMethod(method: string) {
  if (method === (publisher?.method ?? "manual")) return;
  if (method === "keyless") publisher = { method, issuer: "", identities: [] };
  else if (method === "public_key") publisher = { method, pem: "" };
  else if (method === "manual") publisher = null;
  else return;
  onedit();
}
</script>

<fieldset
  class="grid min-w-0 gap-3 text-label text-text-secondary"
  oninput={onedit}
  {disabled}
>
  <legend class="mb-1.5">Publisher verification</legend>
  <Select
    ariaLabel="Verification method"
    {disabled}
    items={methods}
    value={publisher?.method ?? "manual"}
    onValueChange={selectMethod}
  />
  {#if publisher}
    <p>
      Trakkin will only install releases signed by this publisher. Verify the signing details independently before
      adding the source. You can't change the publisher later.
    </p>
    {#if publisher.method === "keyless"}
      <Field label="OIDC issuer">
        <TextInput
          type="url"
          placeholder="https://token.actions.githubusercontent.com"
          required
          spellcheck={false}
          bind:value={publisher.issuer}
        />
      </Field>
      <Field
        label="Certificate identities"
        description="Enter up to four exact HTTPS URLs, one per line. A signature from any listed identity is accepted."
      >
        {#snippet children(hint)}
          <Textarea
            rows={3}
            placeholder="https://github.com/owner/repo/.github/workflows/publish.yaml@refs/heads/main"
            required
            spellcheck={false}
            aria-describedby={hint}
            value={publisher?.method === "keyless" ? publisher.identities.join("\n") : ""}
            oninput={(event) => {
              if (publisher?.method === "keyless") publisher.identities = event.currentTarget.value.split("\n");
            }}
          />
        {/snippet}
      </Field>
    {:else}
      <Field label="Publisher public key (PEM)">
        <Textarea
          class="font-mono"
          required
          bind:value={publisher.pem}
          rows={4}
          spellcheck={false}
        />
      </Field>
    {/if}
  {:else}
    <p>Without a publisher, you must approve each release digest yourself. You can't turn on automatic updates.</p>
  {/if}
</fieldset>
