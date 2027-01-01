<script lang="ts">
import Ellipsis from "@lucide/svelte/icons/ellipsis";
import KeyRound from "@lucide/svelte/icons/key-round";
import LogOut from "@lucide/svelte/icons/log-out";
import Plus from "@lucide/svelte/icons/plus";
import Trash from "@lucide/svelte/icons/trash";
import UserCheck from "@lucide/svelte/icons/user-check";
import UserX from "@lucide/svelte/icons/user-x";
import {
  AlertDialog,
  Button,
  Chip,
  Dialog,
  DropdownMenu,
  IconButton,
  LoadingState,
  MetadataGrid,
  NoResults,
  Notice,
  SearchToolbar,
  Select,
  Table,
  UnavailableState,
} from "@trakkin/svelte";
import { formatTimestamp } from "@trakkin/svelte/format";
import { onDestroy, onMount } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import { deleteUser, listUsers, revokeSessions, setUserAccess, type Account } from "#/lib/api/generated/client.ts";
import { latestRequest } from "#/lib/api/latest-request.ts";
import { administration } from "#/lib/components/layout/navigation.ts";
import SectionFrame from "#/lib/components/layout/SectionFrame.svelte";
import { focusReturn } from "#/lib/state/focus.ts";
import AccountEditor from "#/routes/admin/users/AccountEditor.svelte";

type Confirmation = {
  title: string;
  variant: "danger" | "primary";
  label: string;
  description: string;
  run: () => Promise<unknown>;
};

const statuses = [
  { value: "all", label: "All users" },
  { value: "active", label: "Active" },
  { value: "disabled", label: "Disabled" },
];
const request = latestRequest();
const focus = focusReturn();
let users = $state.raw<Account[]>();
let loading = $state(false);
let loadError = $state("");
let search = $state("");
let status = $state("all");
let selected = $state<Account>();
let editing = $state(false);
let editingAccount = $state<Account>();
let message = $state("");
let confirming = $state(false);
let confirmation = $state<Confirmation>();
let busy = $state(false);
let error = $state("");
const query = $derived(search.trim().toLowerCase());
const visible = $derived(
  users?.filter(
    (user) =>
      (status === "all" || user.disabled === (status === "disabled")) && user.name.toLowerCase().includes(query),
  ) ?? [],
);

onMount(() => void load());

onDestroy(request.cancel);

function passwordAction(user: Account) {
  if (!user.admin) return "Reset password";
  return user.password ? "Change password" : "Add password";
}

function methods(user: Account) {
  return [user.password && "Password", user.oidc && "OpenID Connect"].filter(Boolean).join(" and ") || "None";
}

async function load() {
  const signal = request.start();
  loading = true;
  loadError = "";
  try {
    const loaded = await listUsers({ signal });
    if (!signal.aborted) users = loaded;
  } catch (cause) {
    if (!signal.aborted) loadError = getErrorMessage(cause, "Couldn't load users.");
  } finally {
    if (!signal.aborted) loading = false;
  }
}

function edit(account?: Account) {
  if (!selected) focus.remember();
  selected = undefined;
  editingAccount = account;
  message = "";
  editing = true;
}

function ask(account: Account, action: "access" | "revoke" | "delete") {
  message = "";
  error = "";
  const choices = {
    access: {
      title: account.disabled ? `Enable ${account.name}'s account?` : `Disable ${account.name}'s account?`,
      label: account.disabled ? "Enable account" : "Disable account",
      description: account.disabled
        ? "They'll be able to sign in again."
        : "They'll be signed out on all devices and won't be able to sign back in. Their data will be kept.",
      run: () => setUserAccess(account.id, { disabled: !account.disabled }),
    },
    revoke: {
      title: `Sign ${account.name} out on all devices?`,
      label: "Sign out everywhere",
      description: "They can sign back in at any time.",
      run: () => revokeSessions(account.id),
    },
    delete: {
      title: `Delete ${account.name}'s account?`,
      label: "Delete account",
      description: "This permanently deletes their workspace, connections, saved credentials and sync history.",
      run: () => deleteUser(account.id),
    },
  };
  confirmation = {
    variant: action === "access" && account.disabled ? "primary" : "danger",
    ...choices[action],
  };
  confirming = true;
}

async function confirm() {
  if (!confirmation || busy) return;
  busy = true;
  error = "";
  try {
    await confirmation.run();
    confirming = false;
    await load();
  } catch (cause) {
    error = getErrorMessage(cause, "Couldn't update the account.");
  } finally {
    busy = false;
  }
}
</script>

<SectionFrame
  section={administration}
  refresh={{ label: "Refresh users", loading, onclick: load }}
>
  {#if loadError}
    <UnavailableState
      title="Users unavailable"
      description={loadError}
      onretry={load}
    />
  {:else if !users}
    <LoadingState label="Loading users&hellip;" />
  {:else}
    <SearchToolbar
      label="User filters"
      searchLabel="Search users"
      placeholder="Search by name"
      bind:value={search}
    >
      {#snippet filters()}
        <Select
          ariaLabel="User status"
          items={statuses}
          bind:value={status}
          class="min-w-0 flex-1 sm:w-40 sm:flex-none"
        />
      {/snippet}
      {#snippet actions()}
        <Button
          icon={Plus}
          variant="primary"
          onclick={() => edit()}
        >
          New account
        </Button>
      {/snippet}
    </SearchToolbar>
    <div class="page-gutter @container min-h-0 flex-1 space-y-3 overflow-y-auto py-(--section-gap)">
      {#if message}<Notice tone="success">{message}</Notice>{/if}
      {#if visible.length}
        <Table label="Users">
          {#snippet headings()}
            <th>User</th>
            <th>Status</th>
            <th>Role</th>
            <th>Sign-in</th>
            <th>Sessions</th>
            <th>Last sign-in</th>
            <th
              class="sticky right-0 w-12 bg-surface-raised @max-3xl:border-l @max-3xl:shadow-[-8px_0_10px_-2px_var(--surface-raised)]"
            >
              <span class="sr-only">Actions</span>
            </th>
          {/snippet}
          {#each visible as user (user.id)}
            <tr class="bg-surface-panel hover:bg-surface-raised! focus-within:bg-surface-raised!">
              <td>
                <button
                  class="block max-w-52 cursor-pointer truncate text-left font-medium hover:underline"
                  title={user.name}
                  onclick={(event) => {
                    focus.remember(event.currentTarget);
                    selected = user;
                  }}
                >
                  {user.name}
                </button>
              </td>
              <td>
                <Chip
                  status
                  size="xs"
                  tone={user.disabled ? "neutral" : "success"}
                >
                  {user.disabled ? "Disabled" : "Active"}
                </Chip>
              </td>
              <td>{user.admin ? "Administrator" : "Member"}</td>
              <td class="text-text-muted">{methods(user)}</td>
              <td class="tabular-nums">{user.activeSessions}</td>
              <td class="text-meta text-text-muted">{formatTimestamp(user.lastSignInAt, "Never")}</td>
              <td
                class="sticky right-0 bg-inherit @max-3xl:border-l @max-3xl:shadow-[-8px_0_10px_-2px_var(--surface-panel)]"
              >
                {#if user.admin}
                  <IconButton
                    icon={KeyRound}
                    label={passwordAction(user)}
                    size="sm"
                    variant="ghost"
                    onclick={() => edit(user)}
                  />
                {:else}
                  <DropdownMenu.Root>
                    <DropdownMenu.Trigger>
                      {#snippet child({ props })}
                        <IconButton
                          {...props}
                          icon={Ellipsis}
                          size="sm"
                          variant="ghost"
                          label={`Actions for ${user.name}`}
                        />
                      {/snippet}
                    </DropdownMenu.Trigger>
                    <DropdownMenu.Content align="end">
                      {#if user.password}
                        <DropdownMenu.Item onSelect={() => edit(user)}>
                          <KeyRound
                            size={14}
                            aria-hidden="true"
                          />Reset password
                        </DropdownMenu.Item>
                      {/if}
                      {#if user.activeSessions}
                        <DropdownMenu.Item onSelect={() => ask(user, "revoke")}>
                          <LogOut
                            size={14}
                            aria-hidden="true"
                          />Sign out everywhere
                        </DropdownMenu.Item>
                      {/if}
                      <DropdownMenu.Item onSelect={() => ask(user, "access")}>
                        {#if user.disabled}
                          <UserCheck
                            size={14}
                            aria-hidden="true"
                          />Enable account
                        {:else}
                          <UserX
                            size={14}
                            aria-hidden="true"
                          />Disable account
                        {/if}
                      </DropdownMenu.Item>
                      <DropdownMenu.Item
                        tone="danger"
                        onSelect={() => ask(user, "delete")}
                      >
                        <Trash
                          size={14}
                          aria-hidden="true"
                        />Delete account
                      </DropdownMenu.Item>
                    </DropdownMenu.Content>
                  </DropdownMenu.Root>
                {/if}
              </td>
            </tr>
          {/each}
        </Table>
      {:else}
        <NoResults
          title="No matching users"
          onclear={() => {
            search = "";
            status = "all";
          }}
        />
      {/if}
    </div>
  {/if}
</SectionFrame>

<Dialog.Root
  open={!!selected}
  onOpenChange={(open) => {
    if (!open) selected = undefined;
  }}
>
  <Dialog.Drawer>
    {#if selected}
      {const detail = $derived(selected)}
      <Dialog.Header
        title={detail.name}
        closeLabel="Close account details"
        onclose={() => (selected = undefined)}
      >
        {#snippet description()}
          {detail.admin ? "Administrator" : "Member"} &middot; {detail.disabled ? "Disabled" : "Active"}
        {/snippet}
      </Dialog.Header>
      <Dialog.Body>
        <MetadataGrid
          items={[
            ["Sign-in", methods(detail)],
            ["Active sessions", String(detail.activeSessions)],
            ["Last sign-in", formatTimestamp(detail.lastSignInAt, "Never")],
            ["Account ID", detail.id],
          ]}
        />
      </Dialog.Body>
      {#if detail.admin}
        <Dialog.Footer>
          <Button
            icon={KeyRound}
            onclick={() => edit(detail)}
          >
            {passwordAction(detail)}
          </Button>
        </Dialog.Footer>
      {/if}
    {/if}
  </Dialog.Drawer>
</Dialog.Root>

<AccountEditor
  bind:open={editing}
  account={editingAccount}
  title={editingAccount ? passwordAction(editingAccount) : "New account"}
  onsaved={(result) => {
    message = result;
    void load();
  }}
  onrestorefocus={focus.restore}
/>

{#if confirmation}
  <AlertDialog.Root bind:open={confirming}>
    <AlertDialog.Confirm
      title={confirmation.title}
      variant={confirmation.variant}
      confirmLabel={confirmation.label}
      {busy}
      {error}
      onconfirm={confirm}
    >
      {confirmation.description}
    </AlertDialog.Confirm>
  </AlertDialog.Root>
{/if}
