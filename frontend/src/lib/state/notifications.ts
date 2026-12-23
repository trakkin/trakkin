import { readable } from "svelte/store";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  actNotification,
  clearNotifications as clearNotices,
  listNotifications,
  readNotifications,
  type NoticeAction,
  type Notification,
} from "#/lib/api/generated/client.ts";
import { abortableDelay } from "#/lib/api/polling.ts";
import { currentUser } from "#/lib/state/session.ts";

type NotificationState = { notices: Notification[]; error: string };
const emptyState: NotificationState = { notices: [], error: "" };
let refreshCurrent: (() => Promise<void>) | undefined;

export const notificationState = readable<NotificationState>(emptyState, (set) => {
  let controller: AbortController | undefined;
  const unsubscribe = currentUser.subscribe((user) => {
    controller?.abort();
    set(emptyState);
    if (!user) {
      refreshCurrent = undefined;
      return;
    }
    const current = new AbortController();
    controller = current;
    let sequence = 0;
    let notices: Notification[] = [];

    async function load() {
      const request = ++sequence;
      try {
        const result = await listNotifications({ signal: current.signal });
        if (!current.signal.aborted && request === sequence) {
          notices = result;
          set({ notices, error: "" });
        }
      } catch (cause) {
        if (!current.signal.aborted && request === sequence)
          set({ notices, error: getErrorMessage(cause, "Notifications could not be loaded") });
      }
    }

    refreshCurrent = load;
    void (async () => {
      await load();
      try {
        while (!current.signal.aborted) {
          await abortableDelay(15_000, current.signal);
          await load();
        }
      } catch {}
    })();
  });
  return () => {
    unsubscribe();
    controller?.abort();
    refreshCurrent = undefined;
  };
});

export async function updateNotification(id: string, action: NoticeAction, signal: AbortSignal): Promise<void> {
  await actNotification(id, action, { signal });
  signal.throwIfAborted();
  await refreshCurrent?.();
}

export async function markNotificationsRead(ids: string[], signal: AbortSignal): Promise<void> {
  await readNotifications(ids, { signal });
  signal.throwIfAborted();
  await refreshCurrent?.();
}

export async function clearNotifications(signal: AbortSignal): Promise<void> {
  await clearNotices({ signal });
  signal.throwIfAborted();
  await refreshCurrent?.();
}
