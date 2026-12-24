<script lang="ts">
import ArrowUpRight from "@lucide/svelte/icons/arrow-up-right";
import Bell from "@lucide/svelte/icons/bell";
import Check from "@lucide/svelte/icons/check";
import Package from "@lucide/svelte/icons/package";
import TriangleAlert from "@lucide/svelte/icons/triangle-alert";
import X from "@lucide/svelte/icons/x";
import { Button, EmptyState, IconButton, Notice } from "@trakkin/svelte";
import { Popover } from "bits-ui";
import { tick } from "svelte";
import { getErrorMessage } from "#/lib/api/client.ts";
import type { NoticeAction } from "#/lib/api/generated/client.ts";
import {
  clearNotifications,
  markNotificationsRead,
  notificationState,
  updateNotification,
} from "#/lib/state/notifications.ts";
import { sessionRequest } from "#/lib/state/session.ts";

const titleId = $props.id();
let panel = $state<HTMLDivElement | null>(null);
let open = $state(false);
const notices = $derived($notificationState.notices);
let actionError = $state("");
let readError = $state("");
let pending = $state(new Set<string>());
let clearing = $state(false);
const attempted = new Map<string, number>();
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
  const { signal } = sessionRequest();
  void markNotificationsRead(
    unreadNotices.map((notice) => notice.id),
    signal,
  )
    .then(() => {
      if (!signal.aborted) readError = "";
    })
    .catch((cause) => {
      if (!signal.aborted) readError = getErrorMessage(cause, "Notifications could not be marked as read");
    });
});

async function restorePanelFocus() {
  await tick();
  if (open && document.activeElement === document.body) panel?.focus();
}

async function act(id: string, action: NoticeAction) {
  if (clearing || pending.has(id)) return;
  const { signal } = sessionRequest();
  pending = new Set([...pending, id]);
  try {
    await updateNotification(id, action, signal);
    if (signal.aborted) return;
    actionError = "";
    if (action === "read" && !notices.some((notice) => !notice.readAt)) readError = "";
    await restorePanelFocus();
  } catch (cause) {
    if (!signal.aborted) actionError = getErrorMessage(cause, "Notification could not be updated");
  } finally {
    if (!signal.aborted) pending = new Set([...pending].filter((noticeId) => noticeId !== id));
  }
}

async function clearAll() {
  if (clearing || pending.size || !notices.length) return;
  const { signal } = sessionRequest();
  clearing = true;
  actionError = "";
  try {
    await clearNotifications(signal);
    if (signal.aborted) return;
    readError = "";
    await restorePanelFocus();
  } catch (cause) {
    if (!signal.aborted) actionError = getErrorMessage(cause, "Notifications could not be cleared");
  } finally {
    if (!signal.aborted) clearing = false;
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
  <Popover.Portal>
    <Popover.Content
      bind:ref={panel}
      role="dialog"
      aria-labelledby={titleId}
      side="bottom"
      sideOffset={8}
      collisionPadding={12}
      hideWhenDetached
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        panel?.focus();
      }}
      class="z-50 flex max-h-[min(28rem,var(--bits-popover-content-available-height))] w-[min(24rem,calc(100vw-1.5rem))] flex-col overflow-hidden rounded-panel border border-border-strong bg-surface-overlay text-text-primary shadow-[0_12px_40px_rgb(0_0_0/42%)] outline-none transition-[opacity,transform] duration-(--motion-standard) ease-kinetic data-starting-style:-translate-y-1 data-starting-style:opacity-0 data-ending-style:-translate-y-1 data-ending-style:opacity-0"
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
            disabled={clearing || pending.size > 0 || !notices.length}
            onclick={clearAll}
          >
            {clearing ? "Clearing\u2026" : "Clear all"}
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
              {#if notice.resolvedAt}<Check
                  size={15}
                  class="text-success"
                  aria-hidden="true"
                />
              {:else if notice.severity === "warning" || notice.severity === "error"}<TriangleAlert
                  size={15}
                  class="text-warning"
                  aria-hidden="true"
                />
              {:else if notice.kind === "provider_update"}<Package
                  size={15}
                  aria-hidden="true"
                />
              {:else}<Bell
                  size={15}
                  aria-hidden="true"
                />{/if}
            </div>
            <div class="min-w-0 flex-1">
              <h3
                class="text-label font-[510] wrap-anywhere {notice.resolvedAt || notice.readAt
                  ? 'text-text-secondary'
                  : 'text-text-primary'}"
              >
                {notice.title}
              </h3>
              <p class="mt-1 text-label wrap-anywhere text-text-muted">{notice.message}</p>
              <div class="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-meta text-text-muted">
                <time datetime={new Date(notice.updatedAt).toISOString()}>
                  {new Date(notice.updatedAt).toLocaleString(undefined, {
                    month: "short",
                    day: "numeric",
                    hour: "2-digit",
                    minute: "2-digit",
                  })}
                </time>
                {#if notice.resolvedAt}<span>Resolved</span>{/if}
                {#if notice.href}<a
                    class="inline-flex items-center gap-1 text-text-muted transition-colors hover:text-text-primary"
                    href={notice.href}
                    onclick={() => (open = false)}
                  >
                    View details<ArrowUpRight
                      size={11}
                      aria-hidden="true"
                    />
                  </a>{/if}
              </div>
            </div>
            <div class="-mt-1 -mr-1 flex shrink-0 items-start">
              {#if !notice.readAt}<IconButton
                  size="xs"
                  label={`Mark ${notice.title} as read`}
                  disabled={clearing || pending.has(notice.id)}
                  onclick={() => act(notice.id, "read")}
                >
                  <Check size={13} />
                </IconButton>{/if}
              <IconButton
                size="xs"
                label={`Dismiss ${notice.title}`}
                disabled={clearing || pending.has(notice.id)}
                onclick={() => act(notice.id, "dismiss")}
                icon={X}
              />
            </div>
          </article>
        {:else}{#if !error}<EmptyState
              compact
              icon={Bell}
              title="No notifications"
            />{/if}{/each}
      </div>
    </Popover.Content>
  </Popover.Portal>
</Popover.Root>
