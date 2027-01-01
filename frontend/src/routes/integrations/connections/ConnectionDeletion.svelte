<script lang="ts">
import { AlertDialog, LoadingState } from "@trakkin/svelte";
import { getAbortSignal, onDestroy } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import type { Connection, ConnectionDeletionImpact } from "#/lib/api/connections.ts";
import { deleteConnection, getConnectionDeletionImpact } from "#/lib/api/generated/client.ts";

type Props = {
  connection: Connection | null;
  onclose: () => void;
  ondeleted: (id: string, forget: boolean) => void;
  onrestorefocus: () => void;
};

let { connection, onclose, ondeleted, onrestorefocus }: Props = $props();

const lifetime = new AbortController();
let open = $state(false);
let impact = $state<ConnectionDeletionImpact>();
let forget = $state(false);
let loading = $state(false);
let busy = $state(false);
let error = $state("");
/** Aborted when the dialog closes. Disconnecting goes on without it. */
let visit: AbortSignal;
const blocked = $derived(!impact || impact.activeDiscoveryCount !== "0");

$effect(() => {
  open = !!connection;
  impact = undefined;
  forget = false;
  busy = false;
  error = "";
  loading = !!connection;
  if (!connection) return;
  visit = getAbortSignal();
  void loadImpact(connection.id, visit);
});

onDestroy(() => lifetime.abort());

async function loadImpact(id: string, signal: AbortSignal) {
  try {
    const result = await getConnectionDeletionImpact(id, { signal });
    if (!signal.aborted) impact = result;
  } catch (cause) {
    if (!signal.aborted) error = getErrorMessage(cause, "Couldn't check whether discovery is running.");
  } finally {
    if (!signal.aborted) loading = false;
  }
}

async function confirm() {
  if (!connection || blocked || busy) return;
  const { id } = connection;
  const { signal } = lifetime;
  const current = visit;
  const permanent = forget;
  busy = true;
  error = "";
  try {
    await deleteConnection(id, { confirmed: true, forget }, { signal });
    if (signal.aborted) return;
    ondeleted(id, permanent);
    if (!current.aborted) onclose();
  } catch (cause) {
    if (!current.aborted)
      error = getErrorMessage(
        cause,
        permanent ? "Couldn't forget this connection." : "Couldn't disconnect this account.",
      );
  } finally {
    if (!current.aborted) busy = false;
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
    {busy}
    allowCloseWhileBusy
    disabled={blocked}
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
      {:else if impact && blocked}
        <p class="mt-4 text-label text-danger">Wait for library discovery to finish before disconnecting.</p>
      {:else if impact}
        <label class="mt-4 flex gap-2 text-label">
          <input
            type="checkbox"
            bind:checked={forget}
            disabled={busy}
          />Forget this connection and permanently delete its local libraries and policies
        </label>
      {/if}
    {/snippet}
  </AlertDialog.Confirm>
</AlertDialog.Root>
