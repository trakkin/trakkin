<script lang="ts">
import type { ProviderResponse } from "$/lib/api/generated/client";
import { providerName } from "$/lib/presentation/providers";
import { Plug, Trash } from "@lucide/svelte";
import { IconButton } from "@trakkin/svelte";

type Props = {
  provider: ProviderResponse;
  busy: boolean;
  trusted: boolean;
  onconnect: () => void;
  onremove: () => void;
};

let { provider, busy, trusted, onconnect, onremove }: Props = $props();

const name = $derived(providerName(provider));
</script>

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
