<script lang="ts">
import { AlertDialog, Checkbox, Field, TextInput } from "@trakkin/svelte";
import type { RetainedProviderInstallationSnapshot } from "#/lib/api/generated/client.ts";

type Props = {
  installation?: RetainedProviderInstallationSnapshot;
  busy: boolean;
  pinned: boolean;
  onrestore: (reason: string | null, report: (message: string) => void) => Promise<void>;
  onclose: () => void;
};

let { installation, busy, pinned, onrestore, onclose }: Props = $props();

let recovery = $state(false);
let reason = $state("");
let acknowledged = $state(false);
let error = $state("");
const disabled = $derived(!acknowledged || pinned || (recovery && reason.trim().length < 8));

$effect(() => {
  if (!installation) return;
  acknowledged = false;
  recovery = false;
  reason = "";
  error = "";
});

function confirm() {
  if (disabled || busy) return;
  error = "";
  void onrestore(recovery ? reason.trim() : null, (message) => (error = message));
}
</script>

<AlertDialog.Root
  open={!!installation}
  onOpenChange={(open) => {
    if (!open && !busy) onclose();
  }}
>
  <AlertDialog.Confirm
    title="Restore past version?"
    confirmLabel="Restore version"
    variant="primary"
    {busy}
    {disabled}
    {error}
    onconfirm={confirm}
  >
    Trakkin will restore the saved copy of <strong>v{installation?.version}</strong> for {installation?.platform ||
      "this platform"} and switch to manual updates.
    {#snippet details()}
      <dl class="space-y-2 rounded-panel border border-border-subtle p-3 text-meta text-text-muted">
        <div>
          <dt>Release digest</dt>
          <dd class="mt-0.5 font-mono break-all text-text-secondary">{installation?.indexDigest}</dd>
        </div>
        <div>
          <dt>Binary digest</dt>
          <dd class="mt-0.5 font-mono break-all text-text-secondary">{installation?.binaryDigest}</dd>
        </div>
      </dl>
      <label class="flex cursor-pointer items-start gap-2 text-label text-text-secondary">
        <Checkbox
          disabled={busy}
          bind:checked={recovery}
          title="Record this restore as a recovery"
        />
        Record this restore as a recovery
      </label>
      {#if recovery}
        <Field label="Reason for recovery">
          <TextInput
            disabled={busy}
            maxlength={1024}
            minlength={8}
            required
            placeholder="At least 8 characters"
            bind:value={reason}
          />
        </Field>
      {/if}
      <label class="flex cursor-pointer items-start gap-2 text-label text-text-secondary">
        <Checkbox
          disabled={busy}
          bind:checked={acknowledged}
          title="Restoring a provider does not undo changes to your accounts"
        />
        I understand that restoring this version won't undo changes to my accounts.
      </label>
    {/snippet}
  </AlertDialog.Confirm>
</AlertDialog.Root>
