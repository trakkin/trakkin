<script lang="ts">
import { Dialog } from "@trakkin/svelte";
import {
  addPassword,
  changePassword,
  createUser,
  resetPassword,
  type Account,
  type Credentials,
} from "#/lib/api/generated/client.ts";
import PasswordForm from "#/lib/components/auth/PasswordForm.svelte";

type Props = {
  open: boolean;
  account?: Account;
  title: string;
  opener?: HTMLElement;
  onsaved: (message: string) => void;
};

let { open = $bindable(), account, title, opener, onsaved }: Props = $props();

let busy = $state(false);

async function save(input: Credentials, currentPassword: string) {
  let message: string;
  if (!account) {
    await createUser(input);
    message = `Created an account for ${input.username}.`;
  } else if (!account.admin) {
    await resetPassword(account.id, { password: input.password });
    message = `Password reset for ${account.name}.`;
  } else if (account.password) {
    await changePassword({ currentPassword, password: input.password });
    message = "Password changed.";
  } else {
    await addPassword(input);
    message = "Password added.";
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
        {#if account?.password}
          {account.admin
            ? "You'll be signed out on your other devices."
            : `${account.name} will be signed out on all devices.`}
        {/if}
      {/snippet}
    </Dialog.Header>
    <Dialog.Body>
      <PasswordForm
        label={title}
        accountName={account?.password ? account.name : undefined}
        verifyCurrent={account?.admin && account.password}
        passwordLabel={account?.admin ? "New password" : "Password"}
        backLabel="Cancel"
        bind:busy
        onsave={save}
        onback={() => (open = false)}
      />
    </Dialog.Body>
  </Dialog.Content>
</Dialog.Root>
