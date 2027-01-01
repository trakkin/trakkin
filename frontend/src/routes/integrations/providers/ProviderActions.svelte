<script lang="ts">
import Download from "@lucide/svelte/icons/download";
import Pin from "@lucide/svelte/icons/pin";
import Plug from "@lucide/svelte/icons/plug";
import Trash from "@lucide/svelte/icons/trash";
import { IconButton, Switch } from "@trakkin/svelte";
import type { ProviderResponse } from "#/lib/api/generated/client.ts";
import { providerName } from "#/lib/presentation/providers.ts";

type Props = {
  provider: ProviderResponse;
  busy: boolean;
  trusted: boolean;
  onpolicy: (policy: ProviderResponse["updatePolicy"]) => Promise<void>;
  onconnect: () => void;
  onupdate: () => void;
  onremove: () => void;
};

let { provider, busy, trusted, onpolicy, onconnect, onupdate, onremove }: Props = $props();

let requested = $state<boolean>();
const name = $derived(providerName(provider));
const pinned = $derived(provider.updatePolicy === "pinned");
const automatic = $derived(requested ?? provider.updatePolicy === "automatic");
const updateHint = $derived(
  pinned
    ? "Unpin this release to allow updates"
    : !trusted
      ? "Trust this source before enabling updates"
      : !provider.publisher && !automatic
        ? "Automatic updates require a verified publisher"
        : "Install verified updates automatically",
);

async function setAutomatic(checked: boolean) {
  if (busy || pinned) return;
  requested = checked;
  try {
    await onpolicy(checked ? "automatic" : "manual");
  } finally {
    requested = undefined;
  }
}
</script>

{#if provider.availableUpdate && !pinned}
  <IconButton
    label={`Review update for ${name}`}
    title={`Review update to v${provider.availableUpdate.version}`}
    size="sm"
    variant="success"
    disabled={!trusted || busy}
    onclick={onupdate}
    icon={Download}
  />
{/if}
<label
  class="control-group cursor-pointer text-meta text-text-secondary has-disabled:cursor-not-allowed min-[22.5rem]:mx-1"
  title={updateHint}
>
  Auto updates
  <Switch
    aria-label={`Automatic updates for ${name}`}
    title={updateHint}
    bind:checked={() => automatic, setAutomatic}
    disabled={busy || !trusted || pinned || (!provider.publisher && !automatic)}
  />
</label>
<IconButton
  label={`${pinned ? "Unpin" : "Pin"} release for ${name}`}
  title={pinned ? "Unpin release and return to manual updates" : "Pin this version and digest"}
  aria-pressed={pinned}
  size="sm"
  variant={pinned ? "primary" : "secondary"}
  disabled={busy}
  onclick={() => onpolicy(pinned ? "manual" : "pinned")}
>
  <Pin
    aria-hidden="true"
    class={pinned ? "fill-current" : undefined}
  />
</IconButton>
<IconButton
  label={`Connect ${name}`}
  title="Create connection"
  size="sm"
  disabled={!trusted || busy}
  onclick={onconnect}
  icon={Plug}
/>
<IconButton
  label={`Remove provider ${name}`}
  title="Remove provider"
  size="sm"
  variant="ghost"
  class="hover:text-danger focus-visible:text-danger"
  disabled={busy}
  onclick={onremove}
  icon={Trash}
/>
