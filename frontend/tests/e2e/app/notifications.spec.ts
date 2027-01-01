import type { Notification } from "#/lib/api/generated/client.ts";
import { expect, test } from "#tests/support/app.ts";
import { fallback, json, mockApi } from "#tests/support/legacy.ts";

test("notifications can be read, dismissed and cleared without leaving the page", async ({ page }) => {
  const now = Date.now();
  let notices: Notification[] = ["Update available", "Sync complete"].map((title, index) => ({
    id: String(index),
    title,
    message: "View the latest changes.",
    href: index === 0 ? "https://example.test/releases" : "/synchronization?tab=runs",
    severity: "info",
    kind: "general",
    createdAt: now,
    updatedAt: now,
  }));
  await mockApi(page, async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === "/api/v1/connections") return json(route, []);
    if (path === "/api/v1/notifications") return json(route, notices);
    if (path === "/api/v1/notifications/read") {
      expect(request.postDataJSON()).toEqual(["0", "1"]);
      notices = notices.map((notice) => ({ ...notice, readAt: now }));
    } else if (path === "/api/v1/notifications/0") {
      expect(request.postDataJSON()).toBe("dismiss");
      notices = notices.slice(1);
    } else if (path === "/api/v1/notifications/clear") notices = [];
    else return fallback(route);
    return route.fulfill({ status: 204 });
  });
  await page.goto("/activity");
  const bell = page.getByRole("button", { name: /^Notifications/ });
  await expect(bell).toHaveAccessibleName("Notifications, 2 unread");
  await bell.click();
  const panel = page.getByRole("dialog", { name: "Notifications" });
  await expect(panel.getByRole("article")).toHaveCount(2);
  const links = panel.getByRole("link", { name: "View details" });
  await expect(links.first()).toHaveAttribute("href", "https://example.test/releases");
  await expect(links.last()).toHaveAttribute("href", "/synchronization?tab=runs");
  await expect(bell).toHaveAccessibleName("Notifications");
  await panel.getByRole("button", { name: "Dismiss Update available" }).click();
  await expect(panel.getByRole("article")).toHaveCount(1);
  await panel.getByRole("button", { name: "Clear all" }).click();
  await expect(panel.getByText("No notifications")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(panel).toBeHidden();
  await expect(bell).toBeFocused();
  await expect(page).toHaveURL(/\/activity$/);
});
