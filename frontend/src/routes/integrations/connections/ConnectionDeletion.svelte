<script lang="ts">
import { AlertDialog, LoadingState } from "@trakkin/svelte";
import { onDestroy } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { type Connection, type ConnectionDeletionImpact } from "#/lib/api/connections.ts";
import { deleteConnection, getConnectionDeletionImpact } from "#/lib/api/generated/client.ts";

type Props = {
  connection: Connection | null;
  onclose: () => void;
  ondeleted: (id: string, forget: boolean) => void;
  onrestorefocus: () => void;
};

let { connection, onclose, ondeleted, onrestorefocus }: Props = $props();
let open = $state(false);
let impact = $state<ConnectionDeletionImpact>();
let loading = $state(false);
let deleting = $state(false);
let forget = $state(false);
let error = $state("");
let session = 0;
const controller = new AbortController();
onDestroy(() => controller.abort());

$effect(() => {
  const target = connection;
  const current = ++session;
  open = Boolean(target);
  impact = undefined;
  forget = false;
  deleting = false;
  error = "";
  loading = Boolean(target);
  if (!target) return;
  const inspectionController = new AbortController();
  void getConnectionDeletionImpact(target.id, { signal: inspectionController.signal })
    .then((result) => {
      if (current === session && !controller.signal.aborted) impact = result;
    })
    .catch((cause: unknown) => {
      if (current === session && !inspectionController.signal.aborted && !controller.signal.aborted) {
        error = getErrorMessage(cause, "Could not check whether discovery is running.");
      }
    })
    .finally(() => {
      if (current === session && !controller.signal.aborted) loading = false;
    });
  return () => inspectionController.abort();
});

async function confirm() {
  const target = connection;
  if (!target || !impact || impact.activeDiscoveryCount !== "0" || deleting) return;
  const current = session;
  const permanent = forget;
  deleting = true;
  error = "";
  try {
    await deleteConnection(target.id, { confirmed: true, forget }, { signal: controller.signal });
    if (controller.signal.aborted) return;
    ondeleted(target.id, permanent);
    if (current === session) onclose();
  } catch (cause) {
    if (current === session && !controller.signal.aborted) {
      error = getErrorMessage(
        cause,
        permanent ? "Could not forget this connection." : "Could not disconnect this account.",
      );
    }
  } finally {
    if (current === session && !controller.signal.aborted) deleting = false;
  }
}
</script>

<AlertDialog.Root
  onOpenChange={(value) => {
    if (!value) onclose();
  }}
  bind:open
>
  <AlertDialog.Confirm
    title={`Disconnect ${connection?.displayName ?? "connection"}?`}
    confirmLabel={forget ? "Forget permanently" : "Disconnect"}
    busy={deleting}
    allowCloseWhileBusy
    disabled={!impact || impact.activeDiscoveryCount !== "0"}
    {error}
    onconfirm={confirm}
    onCloseAutoFocus={(event) => {
      event.preventDefault();
      onrestorefocus();
    }}
  >
    Saved credentials will be deleted. Trakkin will disable policies that use this connection. Unless you choose to
    forget it, you can reconnect later and keep your library data and sync records.
    {#snippet details()}
      {#if loading}
        <LoadingState
          inline
          label="Checking for active discovery&hellip;"
        />
      {:else if impact && impact.activeDiscoveryCount !== "0"}
        <p class="mt-4 text-label text-danger">Wait for library discovery to finish before disconnecting.</p>
      {:else if impact}
        <label class="mt-4 flex gap-2 text-label">
          <input
            type="checkbox"
            bind:checked={forget}
            disabled={deleting}
          />Forget this connection and permanently delete its local libraries and policies
        </label>
      {/if}
    {/snippet}
  </AlertDialog.Confirm>
</AlertDialog.Root>
