<script lang="ts">
import CircleCheck from "@lucide/svelte/icons/circle-check";
import ExternalLink from "@lucide/svelte/icons/external-link";
import KeyRound from "@lucide/svelte/icons/key-round";
import { Button, CopyButton, SectionHeading, Select, Spinner } from "@trakkin/svelte";
import type { ConnectionInspection } from "#/lib/api/generated/client.ts";
import type { ConnectionSettingsState } from "#/routes/integrations/connections/connection-settings.svelte.ts";
import SchemaFields from "#/routes/integrations/connections/SchemaFields.svelte";

type Props = {
  settings: ConnectionSettingsState;
  inspection: ConnectionInspection;
  accountName: string;
  providerName?: string;
  discovering: boolean;
};

let { settings, inspection, accountName, providerName = "provider", discovering }: Props = $props();

const auth = $derived(settings.auth);
const step = $derived(auth.step);
const methods = $derived(
  inspection.authenticationMethods.map(({ key, displayName }) => ({ value: key, label: displayName })),
);
</script>

<section
  aria-label="Authentication"
  class="page-gutter space-y-2 border-t border-border-subtle py-3"
>
  <SectionHeading
    level={3}
    icon={KeyRound}
    class="min-h-7"
  >
    Authentication
  </SectionHeading>
  {#if step?.status === "completed"}
    <div class="flex flex-wrap items-center justify-between gap-3">
      <p class="flex min-w-0 items-center gap-2 text-label text-text-secondary">
        <CircleCheck
          aria-hidden="true"
          class="shrink-0 text-success"
          size={16}
        /><span class="wrap-anywhere">Connected as {accountName || "provider account"}</span>
      </p>
      <Button
        size="sm"
        variant="ghost"
        disabled={auth.busy || settings.busy || discovering}
        onclick={auth.reset}
      >
        Sign in again
      </Button>
    </div>
  {:else if step && ["cancelled", "expired", "unsupported"].includes(step.status)}
    {const unsupported = $derived(step.status === "unsupported")}
    <div class="flex flex-wrap items-center justify-between gap-3">
      <p class="min-w-0 flex-[1_1_16rem] text-label text-text-muted">
        {unsupported
          ? "This version of Trakkin can't complete the provider's sign-in request. Try another method or update Trakkin."
          : `Authentication ${step.status}.`}
      </p>
      <Button
        size="sm"
        onclick={auth.reset}
      >
        {unsupported ? "Back to sign-in" : "Retry"}
      </Button>
    </div>
  {:else if step}
    {const prompt = $derived(step.prompt)}
    {const fields = $derived(prompt?.fields ?? [])}
    <div class="grid gap-4">
      {#if prompt?.message}<p class="text-label text-text-secondary">{prompt.message}</p>{/if}
      {#if prompt?.verificationUrl || prompt?.userCode}
        <div class="flex flex-wrap items-center gap-2">
          {#if prompt.verificationUrl}
            <Button
              variant="primary"
              icon={ExternalLink}
              href={prompt.verificationUrl}
              rel="noopener noreferrer"
              target="_blank"
            >
              Open {providerName}
            </Button>
          {/if}
          {#if prompt.userCode}
            <code
              class="rounded-control border border-border-subtle bg-black/15 px-2.5 py-1.5 font-mono text-label text-text-primary"
            >
              {prompt.userCode}
            </code>
            <CopyButton
              value={prompt.userCode}
              label="Copy sign-in code"
            />
          {/if}
        </div>
      {/if}
      <SchemaFields
        drafts={auth.drafts}
        {fields}
        missing={auth.missing}
        onupdate={auth.update}
      />
      <div class="control-group">
        <Button
          size="sm"
          loading={auth.busy}
          onclick={() => auth.advance()}
        >
          {#if step.status === "waiting" && !auth.busy}<Spinner size={13} />{/if}
          {fields.length ? "Continue" : "Check sign-in"}
        </Button>
        <Button
          size="sm"
          variant="ghost"
          loading={auth.cancelling}
          onclick={auth.cancel}
        >
          Cancel
        </Button>
      </div>
    </div>
  {:else if !methods.length}
    <p class="text-label text-text-muted">This provider has no separate sign-in step.</p>
  {:else if settings.method}
    <div class="grid gap-4">
      {#if methods.length > 1}
        <Select
          ariaLabel="Authentication method"
          items={methods}
          disabled={auth.busy}
          triggerClass="w-full sm:w-64"
          value={settings.method.key}
          onValueChange={settings.selectMethod}
        />
      {/if}
      <SchemaFields
        drafts={auth.drafts}
        fields={settings.method.fields}
        missing={auth.missing}
        onupdate={auth.update}
      />
      <Button
        size="sm"
        class="w-fit"
        icon={KeyRound}
        loading={auth.busy}
        disabled={settings.busy || settings.loading}
        onclick={settings.signIn}
      >
        Connect
      </Button>
    </div>
  {/if}
</section>
