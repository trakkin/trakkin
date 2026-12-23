<script lang="ts">
import { Download, PackageOpen } from "@lucide/svelte";
import { Button, Dialog, LoadingState, Notice, UnavailableState } from "@trakkin/svelte";
import { publishedId } from "#/lib/presentation/providers.ts";
import type { providerReleaseWorkflow } from "#/routes/integrations/providers/provider-release-workflow.svelte.ts";
import ProviderReleaseReview from "#/routes/integrations/providers/ProviderReleaseReview.svelte";
import ReleasePolicy from "#/routes/integrations/providers/ReleasePolicy.svelte";

type Props = {
  release: ReturnType<typeof providerReleaseWorkflow>;
  busy: boolean;
  oninstall: (report: (message: string) => void) => Promise<void>;
};

let { release, busy, oninstall }: Props = $props();

const installed = $derived(release.installed);
let failure = $state("");
$effect(() => {
  void release.inspection;
  failure = "";
});

function submit(event: SubmitEvent) {
  event.preventDefault();
  if (busy || release.disabled) return;
  failure = "";
  void oninstall((message) => (failure = message));
}
</script>

<Dialog.Root
  open={release.open}
  onOpenChange={(open) => {
    if (!open) release.close();
  }}
>
  <Dialog.Drawer
    escapeKeydownBehavior={busy ? "ignore" : "close"}
    interactOutsideBehavior={busy ? "ignore" : "close"}
  >
    <form
      class="flex min-h-0 flex-1 flex-col"
      onsubmit={submit}
    >
      <Dialog.Header
        title={installed ? "Review provider release" : "Preview provider release"}
        closeLabel="Close provider release review"
        disabled={busy}
        onclose={release.close}
      />
      <Dialog.Description class="sr-only">
        {publishedId(release.providerId)} &middot; v{release.version}
      </Dialog.Description>
      <Dialog.Body
        flush
        class="overflow-x-hidden"
      >
        {#if !installed}
          <ReleasePolicy
            {release}
            disabled={busy}
            selectable
            class="border-b border-border-subtle bg-surface-raised/35 px-4 py-3 sm:px-5"
          />
        {/if}
        {#if release.loading}
          <LoadingState label="Inspecting release&hellip;" />
        {:else if release.error}
          <UnavailableState
            title="Release unavailable"
            message={release.error}
            retryLabel="Retry inspection"
            retry={() => void release.inspect()}
          />
        {:else if release.inspection}
          <div class="space-y-3 p-4 sm:px-5">
            {#if release.revoked}<Notice tone="warning">
                Trust this source before installing a provider from it.
              </Notice>{/if}
            {#if installed?.updatePolicy === "pinned"}<Notice tone="warning">
                Unpin the installed release before replacing it.
              </Notice>{/if}
            <ProviderReleaseReview
              inspection={release.inspection}
              source={release.source}
              {installed}
            />
          </div>
        {/if}
      </Dialog.Body>
      <Dialog.Footer>
        {#snippet feedback()}{#if failure}<Notice class="mb-2 max-h-24 overflow-y-auto">
              {failure}
            </Notice>{/if}{/snippet}
        <Button
          onclick={release.close}
          disabled={busy}
          variant="ghost"
        >
          Cancel
        </Button>
        <Button
          disabled={release.disabled}
          loading={busy}
          icon={installed ? Download : PackageOpen}
          id="confirm-provider-install"
          type="submit"
          variant="primary"
        >
          {release.action}
        </Button>
      </Dialog.Footer>
    </form>
  </Dialog.Drawer>
</Dialog.Root>
