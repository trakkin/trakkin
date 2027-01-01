import type { Notification } from "#/lib/api/generated/client.ts";
import { mockApi } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";

test(
  "notifications can be read, dismissed and cleared without leaving the page",
  { tag: "@mobile" },
  async ({ page }) => {
    const now = Date.now();
    let notifications: Notification[] = ["Update available", "Sync complete"].map((title, index) => ({
      id: String(index),
      title,
      message: "View the latest changes.",
      href: index === 0 ? "https://example.test/releases" : "/synchronization?tab=runs",
      severity: "info",
      kind: "general",
      createdAt: now,
      updatedAt: now,
    }));
    await mockApi(page, {
      "GET /notifications": () => notifications,
      "POST /notifications/read": ({ body }) => {
        expect(body).toEqual(["0", "1"]);
        notifications = notifications.map((notification) => ({ ...notification, readAt: now }));
      },
      "POST /notifications/0": ({ body }) => {
        expect(body).toBe("dismiss");
        notifications = notifications.slice(1);
      },
      "POST /notifications/clear": () => {
        notifications = [];
      },
    });
    await page.goto("/activity");
    const bell = page.getByRole("button", { name: /^Notifications/ });
    const panel = page.getByRole("dialog", { name: "Notifications" });
    await expect(bell).toHaveAccessibleName("Notifications, 2 unread");
    await bell.click();
    const links = panel.getByRole("link", { name: "View details" });
    await expect(links.first()).toHaveAttribute("href", "https://example.test/releases");
    await expect(links.last()).toHaveAttribute("href", "/synchronization?tab=runs");
    await expect(bell).toHaveAccessibleName("Notifications");
    await panel.getByRole("button", { name: "Dismiss Update available" }).click();
    await expect(panel.getByRole("article")).toHaveCount(1);
    await panel.getByRole("button", { name: "Clear all" }).click();
    await expect(panel.getByText("No notifications")).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(bell).toBeFocused();
  },
);
