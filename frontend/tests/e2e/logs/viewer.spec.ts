import { readFile } from "node:fs/promises";
import { mockApi, reply } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";

function log(message: string, level = "INFO", overrides: object = {}) {
  return {
    cursor: message,
    timestamp: "2030-01-02T03:04:05.123Z",
    level,
    target: "trakkin",
    fields: { message: JSON.stringify(message) },
    spans: [],
    ...overrides,
  };
}

test("the latest logs are shown until someone scrolls up, and are one click away after that", async ({ page }) => {
  const entries = Array.from({ length: 60 }, (_, index) => log(`Message ${index}`));
  await mockApi(page, { "GET /logs": { entries, hasMoreBefore: false, hasMoreAfter: false } });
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

test("logs arrive live, load further back, can be filtered and downloaded in full", async ({ page }) => {
  const retained = JSON.stringify({ fields: { message: "Retained event outside the loaded page" } });
  const live = log("Live event received", "DEBUG");
  await mockApi(page, {
    "GET /logs": ({ query }) =>
      query.get("before") === "HTTP server started"
        ? { entries: [log("Application starting")], hasMoreBefore: false, hasMoreAfter: true }
        : {
            entries: [log("HTTP server started"), log("Database connection unavailable", "ERROR")],
            hasMoreBefore: true,
            hasMoreAfter: false,
          },
    "GET /logs/stream": reply({
      contentType: "text/event-stream",
      body: `event: log\nid: ${live.cursor}\ndata: ${JSON.stringify(live)}\n\n`,
    }),
    "GET /logs/download": reply({ contentType: "application/x-ndjson", body: `${retained}\n` }),
  });
  await page.goto("/admin/logs");
  const started = page.getByText("HTTP server started", { exact: true });
  const failed = page.getByText("Database connection unavailable", { exact: true });
  await expect(page.getByText("Live event received", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Load older logs" }).click();
  await expect(page.getByText("Application starting", { exact: true })).toBeVisible();
  const level = page.getByRole("combobox", { name: "Log level filter" });
  await level.click();
  await page.getByRole("option", { name: "Error" }).click();
  await expect(failed).toBeVisible();
  await expect(started).toBeHidden();
  await page.getByRole("textbox", { name: "Search logs" }).fill("server started");
  await expect(page.getByRole("heading", { name: "No matching logs" })).toBeVisible();
  const downloading = page.waitForEvent("download");
  await page.getByRole("button", { name: "Download diagnostic logs", exact: true }).last().click();
  const download = await downloading;
  expect(download.suggestedFilename()).toBe("trakkin.logs.jsonl");
  expect(await readFile(await download.path(), "utf8")).toBe(`${retained}\n`);
  await page.getByRole("button", { name: "Clear filters" }).click();
  await expect(started).toBeVisible();
  await expect(failed).toBeVisible();
});

test("selected logs are copied as JSON lines, and other text as it is", { tag: "@firefox" }, async ({ page }) => {
  const nested = '{"ordinal":18446744073709551615}';
  await mockApi(page, {
    "GET /logs": {
      entries: [log("First"), log("Second", "ERROR", { fields: { message: '"Second"', nested } }), log("Third")],
      hasMoreBefore: false,
      hasMoreAfter: false,
    },
  });
  await page.goto("/admin/logs");
  await expect(page.getByRole("article")).toHaveCount(3);
  await page.evaluate(() => {
    const output = document.createElement("textarea");
    output.setAttribute("aria-label", "Clipboard output");
    document.body.append(output);
  });
  const output = page.getByRole("textbox", { name: "Clipboard output" });
  const copied = async () => {
    await page.keyboard.press("Control+c");
    await output.fill("");
    await output.press("Control+v");
    return (await output.inputValue()).trim();
  };
  await page.getByRole("feed").evaluate((feed) => {
    const message = (index: number) => feed.querySelectorAll("article")[index].children[3].firstChild!;
    window.getSelection()!.setBaseAndExtent(message(0), 2, message(1), 3);
  });
  const lines = (await copied()).split("\n");
  expect(lines.map((line) => JSON.parse(line).fields.message)).toEqual(["First", "Second"]);
  expect(lines[1]).toContain(`"nested":${nested}`);
  await page.getByRole("heading", { name: "Administration", exact: true }).evaluate((heading) => {
    (document.activeElement as HTMLElement).blur();
    window.getSelection()!.selectAllChildren(heading);
  });
  expect(await copied()).toBe("Administration");
});
