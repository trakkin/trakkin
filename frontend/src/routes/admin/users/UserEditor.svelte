<script lang="ts">
import { Dialog } from "@trakkin/svelte";
import {
  addPassword,
  createUser,
  resetPassword,
  updatePassword,
  type Account,
  type Credentials,
} from "#/lib/api/generated/client.ts";
import PasswordForm from "#/lib/components/auth/PasswordForm.svelte";

type Props = {
  open: boolean;
  user?: Account;
  title: string;
  onsaved: (message: string) => void;
  onrestorefocus: (event: Event) => void;
};

let { open = $bindable(), user, title, onsaved, onrestorefocus }: Props = $props();

let busy = $state(false);

async function save(input: Credentials, currentPassword: string) {
  let message: string;
  if (!user) {
    await createUser(input);
    message = `Created ${input.username}.`;
  } else if (!user.admin) {
    await resetPassword(user.id, { password: input.password });
    message = `Password reset for ${user.name}.`;
  } else if (user.password) {
    await updatePassword({ currentPassword, password: input.password });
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
    onCloseAutoFocus={onrestorefocus}
  >
    <Dialog.Header
      {title}
      closeLabel="Close user editor"
      disabled={busy}
      onclose={() => (open = false)}
    >
      {#snippet description()}
        {#if user?.password}
          {user.admin
            ? "You'll be signed out on your other devices."
            : `${user.name} will be signed out on all devices.`}
        {/if}
      {/snippet}
    </Dialog.Header>
    <Dialog.Body>
      <PasswordForm
        label={user ? title : "Create user"}
        accountName={user?.password ? user.name : undefined}
        verifyCurrent={user?.admin && user.password}
        passwordLabel={user?.admin ? "New password" : "Password"}
        backLabel="Cancel"
        bind:busy
        onsave={save}
        onback={() => (open = false)}
      />
    </Dialog.Body>
  </Dialog.Content>
</Dialog.Root>
