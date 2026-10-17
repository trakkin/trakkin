<script lang="ts">
import type { ProviderResponse } from "$/lib/api/generated/client";
import { providerName } from "$/lib/presentation/providers";
import { Download, Plug, Trash } from "@lucide/svelte";
import { IconButton } from "@trakkin/svelte";

type Props = {
  provider: ProviderResponse;
  busy: boolean;
  trusted: boolean;
  onconnect: () => void;
  onupdate: () => void;
  onremove: () => void;
};

let { provider, busy, trusted, onconnect, onupdate, onremove }: Props = $props();

const name = $derived(providerName(provider));
</script>

{#if provider.availableUpdate}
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
  variant="danger"
  disabled={busy}
  onclick={onremove}
  icon={Trash}
/>
