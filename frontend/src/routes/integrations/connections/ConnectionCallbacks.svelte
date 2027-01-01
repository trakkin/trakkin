<script lang="ts">
import Webhook from "@lucide/svelte/icons/webhook";
import { CopyButton, SectionHeading, TextInput } from "@trakkin/svelte";

type Props = { url: string };

let { url }: Props = $props();
</script>

<section
  aria-label="Provider callbacks"
  class="page-gutter space-y-2 border-t border-border-subtle py-3"
>
  <SectionHeading
    level={3}
    icon={Webhook}
    class="min-h-7"
  >
    Provider callbacks
  </SectionHeading>
  <p class="text-label text-text-muted">
    Add this private URL to your provider's webhooks to receive library changes, whatever you choose above. Check the
    URL again if you change accounts or select different libraries.
  </p>
  <div class="control-group">
    <TextInput
      class="min-w-0 flex-1 font-mono text-meta"
      aria-label="Provider callback URL"
      readonly
      value={url}
    />
    <CopyButton
      iconOnly
      label="Copy callback URL"
      value={url}
    />
  </div>
</section>
