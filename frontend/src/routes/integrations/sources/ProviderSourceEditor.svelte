<script lang="ts">
import { Button, CheckboxField, Dialog, Field, Notice, TextInput } from "@trakkin/svelte";
import { untrack } from "svelte";
import type { CreateProviderSourceRequest, ProviderPublisher } from "#/lib/api/generated/client.ts";
import SourceChecks from "#/lib/components/SourceChecks.svelte";
import { checkInterval, checkSchedule } from "#/lib/presentation/source-checks.ts";
import SourcePublisher from "#/routes/integrations/sources/SourcePublisher.svelte";

type Props = {
  open: boolean;
  onsave: (input: CreateProviderSourceRequest, onerror: (message: string) => void) => Promise<boolean>;
};

let { open = $bindable(false), onsave }: Props = $props();

let form = $state<HTMLFormElement>();
let input = $state<HTMLInputElement>();
let repositoryUrl = $state("");
let checks = $state(checkSchedule());
let publisher = $state<ProviderPublisher | null>(null);
let trusted = $state(false);
let busy = $state(false);
let error = $state("");

$effect(() => {
  if (!open) return;
  untrack(() => {
    repositoryUrl = "";
    checks = checkSchedule();
    publisher = null;
    trusted = false;
    error = "";
  });
});

function resetTrust() {
  trusted = false;
}

function signer(): ProviderPublisher | undefined {
  if (publisher?.method === "keyless") {
    return {
      method: "keyless",
      issuer: publisher.issuer.trim(),
      identities: publisher.identities.map((identity) => identity.trim()).filter(Boolean),
    };
  }
  if (publisher?.method === "public_key") return { method: "public_key", pem: publisher.pem.trim() };
}

function signerProblem(signer?: ProviderPublisher) {
  if (signer?.method === "public_key" && !signer.pem) return "Enter the publisher's public key.";
  if (signer?.method !== "keyless") return "";
  const { issuer, identities } = signer;
  if (!issuer || !identities.length) return "Enter the OIDC issuer and at least one certificate identity.";
  if (identities.length > 4 || new Set(identities).size !== identities.length)
    return "Enter up to four distinct certificate identities.";
  return "";
}

async function save(trustExecution: boolean) {
  if (busy || !form?.reportValidity()) return;
  const publisher = signer();
  error = signerProblem(publisher);
  if (error) return;
  busy = true;
  const saved = await onsave(
    {
      repositoryUrl: repositoryUrl.trim(),
      intervalMinutes: checkInterval(checks),
      trustExecution,
      publisher,
    },
    (message) => (error = message),
  );
  busy = false;
  if (saved) open = false;
}
</script>

<Dialog.Root bind:open>
  <Dialog.Drawer
    escapeKeydownBehavior={busy ? "ignore" : "close"}
    interactOutsideBehavior={busy ? "ignore" : "close"}
    onOpenAutoFocus={(event) => {
      event.preventDefault();
      input?.focus();
    }}
  >
    <form
      bind:this={form}
      class="flex h-full min-h-0 flex-col"
      onsubmit={(event) => {
        event.preventDefault();
        void save(true);
      }}
    >
      <Dialog.Header
        title="Add provider source"
        closeLabel="Close source editor"
        disabled={busy}
        onclose={() => (open = false)}
      />
      <Dialog.Description class="sr-only">Provider repository configuration</Dialog.Description>
      <Dialog.Body class="space-y-(--dialog-padding)">
        <Field label="OCI repository URL">
          <TextInput
            type="url"
            placeholder="http://127.0.0.1:5000/trakkin/trakkin-providers"
            required
            spellcheck={false}
            disabled={busy}
            oninput={resetTrust}
            bind:ref={input}
            bind:value={repositoryUrl}
          />
        </Field>
        <SourcePublisher
          bind:publisher
          onedit={resetTrust}
          disabled={busy}
        />
        <SourceChecks
          bind:checks
          disabled={busy}
        />
        <CheckboxField
          label="I trust this source and allow Trakkin to run its providers"
          description="Providers can run code on this server, access the network and use credentials for their connections."
          bind:checked={trusted}
          disabled={busy}
        />
        {#if error}<Notice>{error}</Notice>{/if}
      </Dialog.Body>
      <Dialog.Footer>
        <Button
          variant="ghost"
          disabled={busy}
          onclick={() => (open = false)}
        >
          Cancel
        </Button>
        <Button
          disabled={busy || !repositoryUrl.trim()}
          onclick={() => save(false)}
        >
          Browse only
        </Button>
        <Button
          type="submit"
          variant="primary"
          loading={busy}
          disabled={!repositoryUrl.trim() || !trusted}
        >
          Trust source
        </Button>
      </Dialog.Footer>
    </form>
  </Dialog.Drawer>
</Dialog.Root>
