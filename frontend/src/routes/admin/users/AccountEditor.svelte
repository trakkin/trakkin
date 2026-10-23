<script lang="ts">
import { createUser, resetPassword, type Account, type Credentials } from "$/lib/api/generated/client";
import PasswordForm from "$/lib/components/auth/PasswordForm.svelte";
import { Dialog } from "@trakkin/svelte";

type Props = {
  open: boolean;
  account?: Account;
  title: string;
  opener?: HTMLElement;
  onsaved: (message: string) => void;
};

let { open = $bindable(), account, title, opener, onsaved }: Props = $props();
let busy = $state(false);

async function save(input: Credentials) {
  let message: string;
  if (!account) {
    await createUser(input);
    message = `Created an account for ${input.username}.`;
  } else {
    await resetPassword(account.id, { password: input.password });
    message = `Password reset for ${account.name}.`;
  }
  open = false;
  onsaved(message);
}
</script>

<Dialog.Root
  {open}
  onOpenChange={(value) => {
    if (!busy) open = value;
  }}
>
  <Dialog.Content
    size="sm"
    escapeKeydownBehavior={busy ? "ignore" : "close"}
    interactOutsideBehavior={busy ? "ignore" : "close"}
    onOpenAutoFocus={(event) => event.preventDefault()}
    onCloseAutoFocus={(event) => {
      if (opener?.isConnected) {
        event.preventDefault();
        opener.focus();
      }
    }}
  >
    <Dialog.Header
      {title}
      closeLabel="Close account editor"
      disabled={busy}
      onclose={() => (open = false)}
    >
      {#snippet description()}
        {#if account}{account.name} will be signed out on all devices.{/if}
      {/snippet}
    </Dialog.Header>
    <Dialog.Body>
      <PasswordForm
        label={title}
        accountName={account?.name}
        backLabel="Cancel"
        bind:busy
        onsave={save}
        onback={() => (open = false)}
      />
    </Dialog.Body>
  </Dialog.Content>
</Dialog.Root>
