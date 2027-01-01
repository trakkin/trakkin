<script lang="ts">
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import Bell from "@lucide/svelte/icons/bell";
import Check from "@lucide/svelte/icons/check";
import Package from "@lucide/svelte/icons/package";
import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
import X from "@lucide/svelte/icons/x";
import { Button, EmptyState, IconButton, Notice, Popover } from "@trakkin/svelte";
import { formatTimestamp } from "@trakkin/svelte/format";
import { tick } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import type { NotificationAction } from "#/lib/api/generated/client.ts";
import {
  clearNotifications,
  markNotificationsRead,
  notificationState,
  updateNotification,
} from "#/lib/state/notifications.ts";

const titleId = $props.id();
let panel = $state<HTMLDivElement | null>(null);
let open = $state(false);
let actionError = $state("");
let readError = $state("");
let pending = $state(new Set<string>());
let clearing = $state(false);
const attempted = new Map<string, number>();
const notices = $derived($notificationState.notices);
const error = $derived(actionError || readError || $notificationState.error);
const unread = $derived(notices.filter((notice) => !notice.readAt && !notice.resolvedAt).length);

$effect(() => {
  if (!open) {
    attempted.clear();
    return;
  }
  const unreadNotices = notices.filter((notice) => !notice.readAt && attempted.get(notice.id) !== notice.updatedAt);
  if (!unreadNotices.length) return;
  for (const notice of unreadNotices) attempted.set(notice.id, notice.updatedAt);
  void markRead(unreadNotices.map(({ id }) => id));
});

async function markRead(ids: string[]) {
  try {
    await markNotificationsRead(ids);
    readError = "";
  } catch (cause) {
    readError = getErrorMessage(cause, "Couldn't mark notifications as read.");
  }
}

async function restorePanelFocus() {
  await tick();
  if (open && document.activeElement === document.body) panel?.focus();
}

async function act(id: string, action: NotificationAction) {
  if (clearing || pending.has(id)) return;
  pending = new Set([...pending, id]);
  try {
    await updateNotification(id, action);
    actionError = "";
    if (action === "read" && !notices.some((notice) => !notice.readAt)) readError = "";
    await restorePanelFocus();
  } catch (cause) {
    actionError = getErrorMessage(cause, "Couldn't update the notification.");
  } finally {
    pending = new Set([...pending].filter((noticeId) => noticeId !== id));
  }
}

async function clearAll() {
  if (clearing || pending.size || !notices.length) return;
  clearing = true;
  actionError = "";
  try {
    await clearNotifications();
    readError = "";
    await restorePanelFocus();
  } catch (cause) {
    actionError = getErrorMessage(cause, "Couldn't clear notifications.");
  } finally {
    clearing = false;
  }
}
</script>

<Popover.Root bind:open>
  <Popover.Trigger>
    {#snippet child({ props })}
      <IconButton
        {...props}
        label={unread ? `Notifications, ${unread} unread` : "Notifications"}
      >
        <span class="relative">
          <Bell
            size={15}
            aria-hidden="true"
          />
          {#if unread}<span class="absolute -top-0.5 -right-0.5 size-1.5 rounded-full bg-accent"></span>{/if}
        </span>
      </IconButton>
    {/snippet}
  </Popover.Trigger>
  <Popover.Content
    bind:ref={panel}
    role="dialog"
    aria-labelledby={titleId}
    flush
    align="end"
    hideWhenDetached
    onOpenAutoFocus={(event) => {
      event.preventDefault();
      panel?.focus();
    }}
    class="max-h-[min(28rem,var(--bits-popover-content-available-height))] w-96"
  >
    <header class="flex shrink-0 items-center justify-between gap-3 border-b border-border-subtle py-2 pr-2 pl-4">
      <h2
        id={titleId}
        class="text-label font-semibold"
      >
        Notifications
      </h2>
      <div class="control-group">
        <Button
          size="sm"
          variant="ghost"
          loading={clearing}
          disabled={pending.size > 0 || !notices.length}
          onclick={clearAll}
        >
          Clear all
        </Button>
        <IconButton
          size="sm"
          label="Close notifications"
          onclick={() => (open = false)}
          icon={X}
        />
      </div>
    </header>
    {#if error}<Notice banner>{error}</Notice>{/if}
    <div class="min-h-0 divide-y divide-border-subtle overflow-y-auto overscroll-contain">
      {#each notices as notice (notice.id)}
        <article class="interactive-row flex gap-2.5 py-3 pr-3 pl-4">
          <div class="mt-0.5 shrink-0 text-text-muted">
            {#if notice.resolvedAt}
              <Check
                size={15}
                class="text-success"
                aria-hidden="true"
              />
            {:else if notice.severity === "warning" || notice.severity === "error"}
              <TriangleAlert
                size={15}
                class="text-warning"
                aria-hidden="true"
              />
            {:else if notice.kind === "provider_update"}
              <Package
                size={15}
                aria-hidden="true"
              />
            {:else}
              <Bell
                size={15}
                aria-hidden="true"
              />
            {/if}
          </div>
          <div class="min-w-0 flex-1">
            <h3
              class="text-label font-medium wrap-anywhere {notice.resolvedAt || notice.readAt
                ? 'text-text-secondary'
                : 'text-text-primary'}"
            >
              {notice.title}
            </h3>
            <p class="mt-1 text-label wrap-anywhere text-text-muted">{notice.message}</p>
            <div class="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-meta text-text-muted">
              <time datetime={new Date(notice.updatedAt).toISOString()}>
                {formatTimestamp(notice.updatedAt)}
              </time>
              {#if notice.resolvedAt}<span>Resolved</span>{/if}
              {#if notice.href}
                <a
                  class="inline-flex items-center gap-1 text-text-muted transition-colors hover:text-text-primary"
                  href={notice.href}
                  onclick={() => (open = false)}
                >
                  View details<ArrowUpRight
                    size={11}
                    aria-hidden="true"
                  />
                </a>
              {/if}
            </div>
          </div>
          <div class="-mt-1 -mr-1 flex shrink-0 items-start">
            {#if !notice.readAt}
              <IconButton
                size="xs"
                label={`Mark ${notice.title} as read`}
                disabled={clearing || pending.has(notice.id)}
                onclick={() => act(notice.id, "read")}
                icon={Check}
              />
            {/if}
            <IconButton
              size="xs"
              label={`Dismiss ${notice.title}`}
              disabled={clearing || pending.has(notice.id)}
              onclick={() => act(notice.id, "dismiss")}
              icon={X}
            />
          </div>
        </article>
      {:else}
        {#if !error}
          <EmptyState
            compact
            icon={Bell}
            title="No notifications"
          />
        {/if}
      {/each}
    </div>
  </Popover.Content>
</Popover.Root>
