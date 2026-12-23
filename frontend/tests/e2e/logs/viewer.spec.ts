import { readFile } from "node:fs/promises";
import { fallback, json, mockApi } from "#tests/support/api.ts";
import { expect, expectNoHorizontalOverflow, test } from "#tests/support/app.ts";

test("jump to latest appears when reading older logs and keeps messages in view", async ({ page }) => {
  const entries = Array.from({ length: 60 }, (_, i) => ({
    cursor: `cursor-${i}`,
    timestamp: "2030-01-02T03:04:05.123Z",
    level: "INFO",
    target: "trakkin::provider::runtime::source::events",
    fields: { message: JSON.stringify(`Message ${i}`) },
    spans: [],
  }));
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/logs") return json(route, { entries, hasMoreBefore: false, hasMoreAfter: false });
    if (path === "/api/v1/logs/stream")
      return route.fulfill({ status: 200, contentType: "text/event-stream", body: ":ping\n\n" });
    return fallback(route);
  });
  await page.goto("/admin/logs");
  const latest = page.getByText("Message 59", { exact: true });
  const jump = page.getByRole("button", { name: "Jump to latest logs" });
  await expect(latest).toBeInViewport({ ratio: 1 });
  await expect(jump).toBeHidden();
  await page.getByRole("feed").evaluate((node) => (node.scrollTop = 0));
  await expect(page.getByText("Message 0", { exact: true })).toBeInViewport({ ratio: 1 });
  await jump.click();
  await expect(latest).toBeInViewport({ ratio: 1 });
  await expect(jump).toBeHidden();
});

test("filters dense stdout-style runtime logs", async ({ page }) => {
  const nested = '{"ordinal":18446744073709551615,"label":"18446744073709551615"}';
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === "/api/v1/logs/download")
      return route.fulfill({
        status: 200,
        headers: {
          "content-type": "application/x-ndjson",
          "content-disposition": 'attachment; filename="trakkin.logs.jsonl"',
        },
        body: `${JSON.stringify({ timestamp: "2030-01-01T00:00:00Z", level: "INFO", target: "trakkin", fields: { message: "Retained event outside the loaded page", "event.name": "task.completed" } })}\n`,
      });
    if (url.pathname === "/api/v1/logs/stream") {
      return route.fulfill({
        status: 200,
        contentType: "text/event-stream",
        body: `event: log\nid: cursor-live\ndata: ${JSON.stringify({
          cursor: "cursor-live",
          timestamp: "2030-01-02T03:04:07.123Z",
          level: "DEBUG",
          target: "trakkin::runtime",
          fields: { message: JSON.stringify("Live event received") },
          spans: [],
        })}\n\n`,
      });
    }
    if (url.pathname === "/api/v1/logs") {
      if (url.searchParams.get("before") === "cursor-info") {
        return json(route, {
          entries: [
            {
              cursor: "cursor-starting",
              timestamp: "2030-01-02T03:04:04.123Z",
              level: "INFO",
              target: "trakkin",
              fields: { message: JSON.stringify("Application starting") },
              spans: [],
            },
          ],
          hasMoreBefore: false,
          hasMoreAfter: true,
        });
      }
      return json(route, {
        entries: [
          {
            cursor: "cursor-info",
            timestamp: "2030-01-02T03:04:05.123Z",
            level: "INFO",
            target: "trakkin",
            fields: { message: JSON.stringify("HTTP server started") },
            spans: [],
          },
          {
            cursor: "cursor-error",
            timestamp: "2030-01-02T03:04:06.123Z",
            level: "ERROR",
            target: "trakkin::database",
            fields: {
              message: JSON.stringify("Database connection unavailable"),
              "database.mode": JSON.stringify("embedded"),
              attempts: "3",
              detail: JSON.stringify("First line\nSecond line"),
              nested,
            },
            span: { name: JSON.stringify("database.start"), "process.instance.id": JSON.stringify("instance-1") },
            spans: [{ name: JSON.stringify("http.request"), "request.id": JSON.stringify("request-1") }],
          },
        ],
        hasMoreBefore: true,
        hasMoreAfter: false,
      });
    }
    return fallback(route);
  });

  await page.goto("/admin/logs");
  await expect(page.getByRole("heading", { name: "Administration" })).toBeVisible();
  await expect(page.getByText("Library operations")).toHaveCount(0);
  await expect(page.getByText("Database connection unavailable", { exact: true })).toBeVisible();
  await expect(page.getByText("HTTP server started", { exact: true })).toBeVisible();
  await expect(page.getByText("Live event received", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Load older logs" }).click();
  await expect(page.getByText("Application starting", { exact: true })).toBeVisible();
  const errorLog = page.getByRole("article", { name: "ERROR log: Database connection unavailable" });
  await expect(errorLog).toContainText("2030-01-02 03:04:06.123Z");
  await expect(errorLog).toContainText("trakkin::database:");
  await expect(errorLog).toContainText("database.mode=embedded");
  await expect(errorLog).toContainText("attempts=3");
  await expect(errorLog).toContainText(`nested=${nested}`);
  await expect(errorLog).toContainText("span.name=database.start");
  await expect(errorLog).toContainText("span.process.instance.id=instance-1");
  await expect(errorLog).toContainText('spans=[{"name":"http.request","request.id":"request-1"}]');

  await page.evaluate(() => {
    const output = document.createElement("textarea");
    output.setAttribute("aria-label", "Clipboard output");
    document.body.append(output);
    const rows = document.querySelectorAll('[role="feed"] article');
    const first = rows[1].children[3].firstChild!;
    const last = rows[2].children[3].firstChild!;
    window.getSelection()!.setBaseAndExtent(first, 5, last, 8);
  });
  const clipboard = page.getByRole("textbox", { name: "Clipboard output" });
  await page.keyboard.press("Control+c");
  await clipboard.focus();
  await page.keyboard.press("Control+v");
  const copiedLines = (await clipboard.inputValue()).trim().split("\n");
  expect(copiedLines).toHaveLength(2);
  expect(copiedLines[1]).toContain(`"nested":${nested}`);
  expect(copiedLines.map((line) => JSON.parse(line))).toEqual([
    {
      timestamp: "2030-01-02T03:04:05.123Z",
      level: "INFO",
      target: "trakkin",
      fields: { message: "HTTP server started" },
    },
    {
      timestamp: "2030-01-02T03:04:06.123Z",
      level: "ERROR",
      target: "trakkin::database",
      fields: {
        message: "Database connection unavailable",
        "database.mode": "embedded",
        attempts: 3,
        detail: "First line\nSecond line",
        nested: JSON.parse(nested),
      },
      span: { name: "database.start", "process.instance.id": "instance-1" },
      spans: [{ name: "http.request", "request.id": "request-1" }],
    },
  ]);

  await page.getByRole("combobox", { name: "Log level filter" }).click();
  await page.getByRole("option", { name: "Error" }).click();
  await expect(page.getByText("HTTP server started", { exact: true })).not.toBeVisible();
  await expect(errorLog).toBeVisible();
  await errorLog.evaluate((element) => {
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    window.getSelection()!.selectAllChildren(element);
  });
  await page.keyboard.press("Control+c");
  await clipboard.fill("");
  await clipboard.focus();
  await page.keyboard.press("Control+v");
  expect(JSON.parse((await clipboard.inputValue()).trim())).toEqual(JSON.parse(copiedLines[1]));

  await page.getByRole("heading", { name: "Administration", exact: true }).evaluate((element) => {
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    window.getSelection()!.selectAllChildren(element);
  });
  await page.keyboard.press("Control+c");
  await clipboard.fill("");
  await clipboard.focus();
  await page.keyboard.press("Control+v");
  await expect(clipboard).toHaveValue("Administration");
  const search = page.getByRole("textbox", { name: "Search logs" });
  await search.fill("Database");
  await search.press("Control+a");
  await search.press("Control+c");
  await clipboard.fill("");
  await clipboard.focus();
  await page.keyboard.press("Control+v");
  await expect(clipboard).toHaveValue("Database");
  await search.fill("");
  await clipboard.evaluate((element) => element.remove());

  await page.getByRole("combobox", { name: "Log level filter" }).click();
  await page.getByRole("option", { name: "All levels" }).click();
  await page.getByRole("textbox", { name: "Search logs" }).fill("server started");
  await expect(page.getByText("Database connection unavailable", { exact: true })).not.toBeVisible();
  await expect(page.getByText("HTTP server started", { exact: true })).toBeVisible();
  await page.getByRole("textbox", { name: "Search logs" }).fill("no-matching-log-entry");
  await expect(page.getByRole("heading", { name: "No matching logs" })).toBeVisible();
  const downloading = page.waitForEvent("download");
  await page
    .getByRole("region", { name: "Runtime logs", exact: true })
    .locator("footer")
    .getByRole("button", { name: "Download diagnostic logs", exact: true })
    .click();
  const download = await downloading;
  expect(download.suggestedFilename()).toBe("trakkin.logs.jsonl");
  const path = await download.path();
  expect(path).not.toBeNull();
  const exported = JSON.parse((await readFile(path!, "utf8")).trim());
  expect(exported.fields.message).toBe("Retained event outside the loaded page");
  await page.getByRole("button", { name: "Clear filters" }).click();
  await expect(page.getByRole("textbox", { name: "Search logs" })).toHaveValue("");
  await expect(page.getByText("HTTP server started", { exact: true })).toBeVisible();
  await expect(errorLog).toBeVisible();
  await expectNoHorizontalOverflow(page);
});
