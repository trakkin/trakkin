import type { RunDetail } from "#/lib/api/generated/client.ts";
import { destination, policy } from "#tests/e2e/synchronization/fixtures.ts";
import { connection, fallback, json, mockApi, runId, source, sourceId } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";

test("refreshing synchronization reloads policies and runs", async ({ page }) => {
  let policies = 0;
  let runs = 0;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, []);
    if (path === "/api/v1/sync/policies") policies++;
    if (path === "/api/v1/sync/runs") runs++;
    return fallback(route);
  });
  await page.goto("/synchronization");
  const main = page.getByRole("main");
  const refresh = main.getByRole("button", { name: "Refresh synchronization" });
  await expect(main.getByRole("heading", { name: "No runs yet" })).toBeVisible();
  await refresh.click();
  await expect.poll(() => [policies, runs]).toEqual([2, 2]);
});

test("previews proposed progress and approves the run explicitly", async ({ page, isMobile }) => {
  const preview: RunDetail = {
    impact: {
      pending: 9,
      entries: 2,
      clearances: 0,
      ratingChanges: 1,
      statusChanges: 2,
      completionChanges: 0,
      listRemovals: 0,
      entryRemovals: 0,
      noteChanges: 0,
      history: 0,
      undated: 3,
    },
    run: {
      id: runId,
      name: policy.draft.name,
      trigger: "manual",
      reviewToken: "review-token",
      status: "previewed",
      createdAt: 0,
      findingCount: 0,
      writeCount: 9,
      policyId: policy.id,
    },
    nextWriteCursor: "next-writes",
    mappingRevision: "example-revision",
    request: { ...policy.draft.request, selections: [{ data: "progress", resolver: "union" }] },
    writes: [
      {
        id: "write",
        artwork: { portrait: null, square: null, landscape: null },
        attempts: 0,
        status: "review",
        position: [
          { axis: "season", value: "2" },
          { axis: "episode", value: "5" },
        ],
        sourcePosition: [{ axis: "episode", value: "17" }],
        undated: false,
        document: {
          destination,
          itemKey: "42",
          references: ["example.tracker://media/42"],
          interpretation: "fixture",
          derivedStatus: false,
          title: "Sparse show",
          effects: ["progress"],
          progressCounters: [
            { reference: "example.tracker://media/42", field: "episode", axis: "episode", ticksPerUnit: 3 },
          ],
          fields: [{ field: { kind: "progress", axis: "episode" }, value: { kind: "count", value: 5 } }],
          before: [{ field: { kind: "progress", axis: "episode" }, value: { kind: "count", value: 2 } }],
          contributors: [
            {
              source: sourceId,
              itemKey: "episode/5",
              rounded: false,
              observation: { field: { kind: "progress", axis: "position" }, value: { kind: "count", value: 10 } },
              progressCounter: {
                reference: "example.source://item/5",
                field: "position",
                axis: "episode",
                ticksPerUnit: 6,
              },
            },
          ],
          operation: "update",
          origin: "policy",
        },
      },
    ],
  };
  let applied = false;
  let polls = 0;
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections")
      return json(route, [
        { ...connection, sources: [source, { ...source, id: destination, displayName: "Tracker" }] },
      ]);
    if (path === "/api/v1/sync/policies") return json(route, [policy]);
    if (path === `/api/v1/sync/policies/${policy.id}/runs`) {
      expect(route.request().postDataJSON()).toEqual({ preview: true });
      return json(route, { run: { ...preview.run, status: "queued", writeCount: 0 }, writes: [] });
    }
    if (path === `/api/v1/sync/runs/${runId}`) {
      if (applied) return json(route, { ...preview, run: { ...preview.run, status: "completed" } });
      if (++polls === 1) return json(route, { run: { ...preview.run, status: "planning", writeCount: 0 }, writes: [] });
      return json(route, preview);
    }
    if (path === `/api/v1/sync/runs/${runId}/writes`) {
      expect(new URL(route.request().url()).searchParams.get("cursor")).toBe("next-writes");
      const [first] = preview.writes;
      return json(route, {
        writes: Array.from({ length: 8 }, (_, index) => ({
          ...first,
          id: `write-${index}`,
          document: { ...first.document, title: `Item ${index + 2}` },
        })),
      });
    }
    if (path === `/api/v1/sync/runs/${runId}/review`) {
      expect(route.request().postDataJSON()).toEqual({ reviewToken: "review-token", decision: { action: "approve" } });
      applied = true;
      return json(route, { ...preview, run: { ...preview.run, status: "applying" } });
    }
    return fallback(route);
  });
  await page.goto("/synchronization");
  const policiesRegion = page.getByRole("region", { name: "Synchronization policies" });
  await expect(policiesRegion.getByRole("heading", { name: policy.draft.name })).toBeVisible();
  await expect(policiesRegion.getByRole("button", { name: "Create policy" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Refresh synchronization" })).toBeEnabled();
  await page.getByRole("button", { name: "Preview", exact: true }).click();
  const details = page.getByRole("region", { name: "Run details" });
  await expect(details.getByText("Planning changes\u2026")).toBeVisible();
  await expect(details.getByText("Sparse show", { exact: true })).toBeVisible();
  expect(polls).toBeGreaterThanOrEqual(2);
  const dialog = page.getByRole("dialog", { name: policy.draft.name });
  const changes = details.getByRole("list", { name: "Run changes" });
  await expect(changes.getByText("Episode progress", { exact: true })).toBeVisible();
  await expect(details.getByText("Tracker", { exact: true })).toBeVisible();
  await expect(changes.getByRole("definition")).toHaveText([
    "Before: 2/3 episode (2 ticks)",
    "After: 5/3 episode (5 ticks)",
  ]);
  await expect(details.getByText(/9 pending changes/)).toBeVisible();
  await expect(details.getByText(/2 new entries/)).toBeVisible();
  await expect(details.getByText(/1 rating change\b/)).toBeVisible();
  await expect(details.getByText(/3 without a date/)).toBeVisible();
  await expect(details.getByText("Season 2, Episode 5 (from Episode 17)").first()).toBeVisible();
  await details.getByRole("tab", { name: "Rules" }).click();
  await expect(details.getByText("Mapping revision: example-revision")).toBeVisible();
  await expect(details.getByText(/Combine progress/)).toBeVisible();
  await details.getByRole("tab", { name: "Changes (9)" }).click();
  await changes.getByRole("button", { name: "Sparse show" }).click();
  await changes.getByText("How Trakkin chose these values").click();
  await expect(changes.getByText("Destination key: 42")).toBeVisible();
  await expect(changes.getByText(/Position progress: 5\/3 episode \(10 ticks\)/)).toBeVisible();
  await expect(changes.getByText("example.tracker://media/42")).toBeVisible();
  await details.getByRole("button", { name: "Load more changes" }).click();
  const expand = dialog.getByRole("button", { name: "Expand", exact: true });
  if (isMobile) {
    await expect(expand).toHaveCount(0);
  } else {
    await expand.click();
    await expect(changes.getByRole("listitem").first().getByText("Destination key: 42")).toBeVisible();
    await dialog.getByRole("button", { name: "Collapse", exact: true }).click();
    await expect(expand).toBeVisible();
  }
  expect(await dialog.evaluate((element) => element.scrollWidth <= element.clientWidth)).toBe(true);
  const last = changes.getByRole("heading", { name: "Item 9" });
  await last.scrollIntoViewIfNeeded();
  await expect(last).toBeInViewport();
  await expect(dialog.getByRole("heading", { name: policy.draft.name })).toBeInViewport();
  await expect(details.getByRole("tab", { name: "Changes (9)" })).toBeInViewport();
  const approve = details.getByRole("button", { name: "Approve all changes", exact: true });
  await expect(approve).toBeInViewport();
  expect(applied).toBe(false);
  await approve.click();
  await expect.poll(() => applied).toBe(true);
});

test("a series loads on expansion and keeps the reviewed episode visible across pages", async ({ page }) => {
  let skipped = false;
  let requests = 0;
  const poster = `/api/v1/sources/${destination}/items/736572696573/artwork/portrait`;
  const still = `/api/v1/sources/${destination}/items/3432/artwork/landscape`;
  const change = {
    id: "first",
    artwork: { portrait: null, square: null, landscape: still },
    status: "review",
    attempts: 0,
    position: [],
    sourcePosition: [],
    undated: false,
    document: {
      destination,
      itemKey: "42",
      title: "First title",
      references: [],
      interpretation: "fixture",
      derivedStatus: false,
      fields: [{ field: { kind: "rating" }, value: null }],
      before: [],
      contributors: [],
      operation: "update",
      origin: "policy",
      effects: ["rating"],
    },
  };
  const detail = () => ({
    run: {
      id: runId,
      name: "Two pages",
      status: "awaiting_review",
      trigger: "manual",
      reviewToken: "review-token",
      createdAt: 0,
      writeCount: 2,
      findingCount: 0,
    },
    groups: [
      {
        destination,
        parent: "series/42",
        title: "Test series",
        artwork: { portrait: poster, square: null, landscape: null },
        count: 2,
        pending: skipped ? 1 : 2,
        attention: skipped ? 1 : 2,
        entries: 0,
      },
    ],
    writes: [],
    impact: { pending: skipped ? 1 : 2, clearances: skipped ? 1 : 2 },
  });
  await mockApi(page, async (route) => {
    const url = new URL(route.request().url());
    if (url.pathname === poster || url.pathname === still)
      return route.fulfill({ contentType: "image/svg+xml", body: '<svg xmlns="http://www.w3.org/2000/svg"/>' });
    if (url.pathname === "/api/v1/sync/runs/" + runId) return json(route, detail());
    if (url.pathname === "/api/v1/sync/runs/" + runId + "/review") {
      expect(route.request().postDataJSON()).toEqual({
        reviewToken: "review-token",
        writes: ["later"],
        decision: { action: "skip" },
      });
      skipped = true;
      return json(route, detail());
    }
    if (url.pathname === "/api/v1/sync/runs/" + runId + "/writes") {
      requests++;
      expect(url.searchParams.get("destination")).toBe(destination);
      expect(url.searchParams.get("parent")).toBe("series/42");
      if (!url.searchParams.has("cursor")) return json(route, { writes: [change], nextCursor: "first" });
      expect(url.searchParams.get("cursor")).toBe("first");
      return json(route, {
        writes: [
          {
            ...change,
            id: "later",
            status: skipped ? "skipped" : "review",
            document: { ...change.document, title: "Later title" },
          },
        ],
      });
    }
    return fallback(route);
  });
  await page.goto("/synchronization?run=" + runId);
  const dialog = page.getByRole("dialog", { name: "Two pages" });
  await expect(dialog.getByText("2 to check")).toBeVisible();
  await expect(dialog.locator("img")).toHaveAttribute("src", poster);
  expect(requests).toBe(0);
  await dialog.getByText("Test series").click();
  await expect(dialog.getByRole("button", { name: "First title" })).toBeVisible();
  await expect(dialog.getByRole("listitem").locator("img")).toHaveAttribute("src", still);
  await dialog.getByRole("button", { name: "Load more changes" }).click();
  const later = dialog.getByRole("listitem").filter({ hasText: "Later title" });
  await expect(later).toContainText("This change clears a value.");
  await later.getByRole("button", { name: "Later title" }).click();
  await later.getByRole("button", { name: "Skip", exact: true }).click();
  await expect(later).toContainText("Skipped");
  await expect(later.getByRole("button", { name: "Approve" })).toHaveCount(0);
  await expect(dialog.getByText(/1 pending change/)).toBeVisible();
  await expect(dialog.getByRole("button", { name: "Approve all changes" })).toBeEnabled();
});

test("a preview racing an automatic run opens its review until the user cancels it", async ({ page }) => {
  let status = "";
  let starts = 0;
  await mockApi(page, async (route) => {
    const { pathname } = new URL(route.request().url());
    if (pathname === "/api/v1/sync/policies") {
      const activeRun = status === "awaiting_review" ? { id: runId, status } : null;
      return json(route, [{ ...policy, activeRun }]);
    }
    if (pathname === `/api/v1/sync/policies/${policy.id}/runs`) {
      starts++;
      status = "awaiting_review";
      return json(route, { code: "synchronization_changed", message: "Run in progress", fieldProblems: [] }, 409);
    }
    if (pathname === `/api/v1/sync/runs/${runId}`) {
      return json(route, {
        run: {
          id: runId,
          policyId: policy.id,
          name: policy.draft.name,
          status,
          trigger: "source_change",
          createdAt: 0,
          writeCount: 1,
          findingCount: 0,
        },
        writes: [],
      });
    }
    if (pathname === `/api/v1/sync/runs/${runId}/cancel`) {
      status = "cancelled";
      return route.fulfill({ status: 204 });
    }
    return fallback(route);
  });
  await page.goto("/synchronization");
  const preview = page.getByRole("button", { name: "Preview", exact: true });
  const dialog = page.getByRole("dialog");
  await preview.click();
  await expect(dialog.getByText("Awaiting review")).toBeVisible();
  await dialog.getByRole("button", { name: "Close run" }).click();
  await page.getByRole("button", { name: "Review changes" }).click();
  await expect(dialog.getByText("Awaiting review")).toBeVisible();
  expect(starts).toBe(1);
  await dialog.getByRole("button", { name: "Cancel run" }).click();
  await expect(dialog.getByText("Cancelled", { exact: true })).toBeVisible();
  await dialog.getByRole("button", { name: "Close run" }).click();
  await expect(preview).toBeVisible();
});

test("automatic runs appear and finish without a manual refresh", async ({ page }) => {
  await page.clock.install();
  let status = "";
  await mockApi(page, async (route) => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/api/v1/connections") return json(route, []);
    if (path === "/api/v1/sync/runs")
      return json(route, {
        runs: status
          ? [
              {
                name: "Evening sync",
                createdAt: Date.now(),
                id: runId,
                status,
                trigger: "source_change",
                writeCount: 0,
                findingCount: 0,
              },
            ]
          : [],
      });
    return fallback(route);
  });
  await page.goto("/synchronization");
  const history = page.getByRole("region", { name: "Run history" });
  await expect(history.getByRole("heading", { name: "No runs yet" })).toBeVisible();
  status = "planning";
  await page.clock.fastForward(16_000);
  await expect(history.getByRole("button", { name: /Evening sync.*Planning/ })).toBeVisible();
  status = "completed";
  await page.clock.fastForward(3_000);
  await expect(history.getByRole("button", { name: /Evening sync.*Completed/ })).toBeVisible();
});

test("policy history stays filtered after reload and can be cleared without opening the policy list", async ({
  page,
}) => {
  const requests: URLSearchParams[] = [];
  await mockApi(page, async (route) => {
    const { pathname, searchParams } = new URL(route.request().url());
    if (pathname === "/api/v1/sync/policies") return json(route, [policy]);
    if (pathname === "/api/v1/sync/runs") {
      requests.push(searchParams);
      return json(route, {
        runs: [
          {
            id: runId,
            policyId: policy.id,
            name: policy.draft.name,
            trigger: "source_change",
            status: "awaiting_review",
            createdAt: 0,
            writeCount: 3,
            findingCount: 0,
          },
        ],
        nextCursor: null,
      });
    }
    return fallback(route);
  });
  await page.goto("/synchronization");
  await page.getByRole("link", { name: `Run history for ${policy.draft.name}` }).click();
  const toggle = page.getByRole("button", { name: /^Policies/ });
  await expect(toggle).toHaveAttribute("aria-expanded", "false");
  await expect.poll(() => requests.at(-1)?.get("policyId")).toBe(policy.id);
  const status = page.getByRole("combobox", { name: "Filter runs by status" });
  await status.click();
  await page.getByRole("option", { name: "Awaiting review" }).click();
  await expect(page).toHaveURL(/status=awaiting_review/);
  await page.reload();
  await expect(status).toContainText("Awaiting review");
  await expect(page.getByRole("combobox", { name: "Filter runs by policy" })).toContainText(policy.draft.name);
  await page.getByRole("button", { name: "Clear run filters" }).click();
  await expect.poll(() => requests.at(-1)?.toString()).toBe("");
  await toggle.click();
  await expect(page.getByRole("button", { name: "Edit policy" })).toBeVisible();
});
