import { refreshWhileVisible } from "@trakkin/svelte/polling";
import { readable } from "svelte/store";
import { getErrorMessage } from "#/lib/api/client.ts";
import {
  dismissNotifications,
  listNotifications,
  readNotifications,
  updateNotification as applyNotificationAction,
  type Notification,
  type NotificationAction,
} from "#/lib/api/generated/client.ts";
import { currentUser } from "#/lib/state/session.ts";

type NotificationState = { notices: Notification[]; error: string };

const emptyState: NotificationState = { notices: [], error: "" };
let refresh: (() => Promise<void>) | undefined;

export const notificationState = readable<NotificationState>(emptyState, (set) => {
  let lifetime: AbortController | undefined;

  function stop() {
    lifetime?.abort();
    refresh = undefined;
  }

  const unsubscribe = currentUser.subscribe((user) => {
    stop();
    set(emptyState);
    if (!user) return;
    lifetime = new AbortController();
    let notices: Notification[] = [];
    refresh = refreshWhileVisible(
      lifetime.signal,
      () => 15_000,
      async (signal) => {
        const result = await listNotifications({ signal });
        if (signal.aborted) return;
        notices = result;
        set({ notices, error: "" });
      },
      (cause) => set({ notices, error: getErrorMessage(cause, "Couldn't load notifications.") }),
    );
    void refresh();
  });

  return () => {
    unsubscribe();
    stop();
  };
});

export async function updateNotification(id: string, action: NotificationAction) {
  await applyNotificationAction(id, action);
  await refresh?.();
}

export async function markNotificationsRead(ids: string[]) {
  await readNotifications(ids);
  await refresh?.();
}

export async function clearNotifications() {
  await dismissNotifications();
  await refresh?.();
}
