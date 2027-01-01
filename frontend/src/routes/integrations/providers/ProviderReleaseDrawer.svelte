<script lang="ts">
import Download from "@lucide/svelte/icons/download";
import PackageOpen from "@lucide/svelte/icons/package-open";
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

let error = $state("");
const installed = $derived(release.installed);

$effect(() => {
  void release.inspection;
  error = "";
});

function submit(event: SubmitEvent) {
  event.preventDefault();
  if (busy || release.disabled) return;
  error = "";
  void oninstall((message) => (error = message));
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
        <ReleasePolicy
          {release}
          disabled={busy}
          class="border-b border-border-subtle bg-surface-raised/35 px-(--dialog-padding) py-(--toolbar-padding)"
        />
        {#if release.loading}
          <LoadingState label="Inspecting release&hellip;" />
        {:else if release.error}
          <UnavailableState
            title="Release unavailable"
            description={release.error}
            onretry={() => release.inspect()}
          />
        {:else if release.inspection}
          <div class="space-y-3 p-(--dialog-padding)">
            {#if release.revoked}
              <Notice tone="warning">Trust this source before installing a provider from it.</Notice>
            {/if}
            {#if installed?.updatePolicy === "pinned"}
              <Notice tone="warning">Unpin this release before changing its version.</Notice>
            {/if}
            <ProviderReleaseReview
              inspection={release.inspection}
              source={release.source}
              {installed}
            />
          </div>
        {/if}
      </Dialog.Body>
      <Dialog.Footer>
        {#snippet feedback()}
          {#if error}
            <Notice class="mb-2 max-h-24 overflow-y-auto">
              {error}
            </Notice>
          {/if}
        {/snippet}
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
