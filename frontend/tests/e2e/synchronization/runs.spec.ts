import type { WriteDetail } from "#/lib/api/generated/client.ts";
import { apiError, mockApi, reply } from "#tests/support/api.ts";
import { expect, test } from "#tests/support/app.ts";
import { noArtwork } from "#tests/support/catalog.ts";
import { connection, library, libraryId } from "#tests/support/connections.ts";
import { destinationId, policy, policyId, runDetail, runId } from "#tests/support/synchronization.ts";

type Change = Omit<Partial<WriteDetail>, "document"> & { document?: Partial<WriteDetail["document"]> };

function write({ document, ...overrides }: Change = {}): WriteDetail {
  return {
    id: "write",
    artwork: noArtwork,
    attempts: 0,
    position: [],
    sourcePosition: [],
    status: "review",
    undated: false,
    document: {
      before: [],
      contributors: [],
      derivedStatus: false,
      destination: destinationId,
      effects: [],
      fields: [],
      interpretation: "fixture",
      itemKey: "42",
      operation: "update",
      origin: "policy",
      references: [],
      title: "First title",
      ...document,
    },
    ...overrides,
  };
}

test(
  "a preview shows its proposed changes and applies them only after approval",
  { tag: ["@firefox", "@mobile"] },
  async ({ page, isMobile }) => {
    await page.clock.install();
    const counter = { axis: "episode", field: "episode", reference: "example.tracker://media/42" };
    const change = write({
      position: [
        { axis: "season", value: "2" },
        { axis: "episode", value: "5" },
      ],
      sourcePosition: [{ axis: "episode", value: "17" }],
      document: {
        title: "Sparse show",
        effects: ["progress"],
        references: [counter.reference],
        progressCounters: [{ ...counter, ticksPerUnit: 3 }],
        before: [{ field: { kind: "progress", axis: "episode" }, value: { kind: "count", value: 2 } }],
        fields: [{ field: { kind: "progress", axis: "episode" }, value: { kind: "count", value: 5 } }],
        contributors: [
          {
            source: libraryId,
            itemKey: "episode/5",
            rounded: false,
            observation: { field: { kind: "progress", axis: "position" }, value: { kind: "count", value: 10 } },
            progressCounter: { ...counter, field: "position", ticksPerUnit: 6 },
          },
        ],
      },
    });
    const preview = runDetail({
      run: { status: "previewed", writeCount: 9 },
      impact: { pending: 9, entries: 2, ratingChanges: 1, undated: 3 },
      mappingRevision: "example-revision",
      request: { ...policy().draft.request, selections: [{ data: "progress", resolver: "union" }] },
      nextWriteCursor: "next-writes",
      writes: [change],
    });
    let approved = false;
    await mockApi(page, {
      "GET /connections": [
        connection({ sources: [library(), library({ id: destinationId, displayName: "Tracking library" })] }),
      ],
      "GET /sync/policies": [policy()],
      "POST /sync/policies/*/runs": ({ body }) => {
        expect(body).toEqual({ preview: true });
        return runDetail({ run: { status: "planning" } });
      },
      "GET /sync/runs/*": () => (approved ? runDetail({ ...preview, run: { status: "completed" } }) : preview),
      "GET /sync/runs/*/writes": ({ query }) => {
        expect(query.get("cursor")).toBe("next-writes");
        return {
          writes: Array.from({ length: 8 }, (_, index) =>
            write({ id: `write-${index}`, document: { title: `Item ${index + 2}` } }),
          ),
        };
      },
      "POST /sync/runs/*/review": ({ body }) => {
        expect(body).toEqual({ reviewToken: "review-token", decision: { action: "approve" } });
        approved = true;
        return runDetail({ ...preview, run: { status: "applying" } });
      },
    });
    await page.goto("/synchronization");
    await page.getByRole("button", { name: "Preview", exact: true }).click();
    const dialog = page.getByRole("dialog", { name: "Library merge" });
    const changes = dialog.getByRole("list", { name: "Run changes" });
    await expect(dialog.getByText("Planning changes\u2026")).toBeVisible();
    await page.clock.runFor(1_000);
    await expect(changes.getByText("Sparse show", { exact: true })).toBeVisible();
    await expect(changes.getByRole("definition")).toHaveText([
      "Before: 2/3 episode (2 ticks)",
      "After: 5/3 episode (5 ticks)",
    ]);
    await expect(dialog.getByText("Season 2, Episode 5 (from Episode 17)").first()).toBeVisible();
    for (const impact of [/9 pending changes/, /2 new entries/, /1 rating change\b/, /3 without a date/])
      await expect(dialog.getByText(impact)).toBeVisible();
    await dialog.getByRole("tab", { name: "Rules" }).click();
    await expect(dialog.getByText("Mapping revision: example-revision")).toBeVisible();
    await expect(dialog.getByText(/Combine progress/)).toBeVisible();
    await dialog.getByRole("tab", { name: "Changes (9)" }).click();
    await changes.getByRole("button", { name: "Sparse show" }).click();
    await changes.getByText("How Trakkin chose these values").click();
    await expect(changes.getByText(/Position progress: 5\/3 episode \(10 ticks\)/)).toBeVisible();

    await dialog.getByRole("button", { name: "Load more changes" }).click();
    const expand = dialog.getByRole("button", { name: "Expand", exact: true });
    if (isMobile) await expect(expand).toHaveCount(0);
    else await expand.click();
    const last = changes.getByRole("heading", { name: "Item 9" });
    await last.scrollIntoViewIfNeeded();
    await expect(last).toBeInViewport();
    await expect(dialog.getByRole("tab", { name: "Changes (9)" })).toBeInViewport();
    const approve = dialog.getByRole("button", { name: "Approve all changes", exact: true });
    await expect(approve).toBeInViewport();
    expect(approved).toBe(false);
    await approve.click();
    await expect.poll(() => approved).toBe(true);
  },
);

test("a series loads its changes when opened and skips them one by one", async ({ page }) => {
  const poster = `/api/v1/sources/${destinationId}/items/736572696573/artwork/portrait`;
  const still = `/api/v1/sources/${destinationId}/items/3432/artwork/landscape`;
  const document = { effects: ["rating" as const], fields: [{ field: { kind: "rating" as const }, value: null }] };
  let skipped = false;
  let reads = 0;
  const detail = () => {
    const pending = skipped ? 1 : 2;
    return runDetail({
      run: { name: "Two pages", writeCount: 2 },
      impact: { pending, clearances: pending },
      groups: [
        {
          artwork: { ...noArtwork, portrait: poster },
          attention: pending,
          count: 2,
          destination: destinationId,
          entries: 0,
          parent: "series/42",
          pending,
          title: "Test series",
        },
      ],
    });
  };
  await mockApi(page, {
    "GET /sources/*/items/*/artwork/*": reply({
      contentType: "image/svg+xml",
      body: '<svg xmlns="http://www.w3.org/2000/svg"/>',
    }),
    "GET /sync/runs/*": detail,
    "GET /sync/runs/*/writes": ({ query }) => {
      reads += 1;
      expect(query.get("destination")).toBe(destinationId);
      expect(query.get("parent")).toBe("series/42");
      if (!query.has("cursor"))
        return {
          writes: [write({ id: "first", artwork: { ...noArtwork, landscape: still }, document })],
          nextCursor: "first",
        };
      const status = skipped ? "skipped" : "review";
      return { writes: [write({ id: "later", status, document: { ...document, title: "Later title" } })] };
    },
    "POST /sync/runs/*/review": ({ body }) => {
      expect(body).toEqual({ reviewToken: "review-token", writes: ["later"], decision: { action: "skip" } });
      skipped = true;
      return detail();
    },
  });
  await page.goto(`/synchronization?run=${runId}`);
  const dialog = page.getByRole("dialog", { name: "Two pages" });
  await expect(dialog.getByText("2 to check")).toBeVisible();
  await expect(dialog.locator("img")).toHaveAttribute("src", poster);
  expect(reads).toBe(0);
  await dialog.getByText("Test series").click();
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

test("a preview that meets an automatic run opens that run for review", async ({ page }) => {
  let status: "awaiting_review" | "cancelled" | undefined;
  let starts = 0;
  await mockApi(page, {
    "GET /sync/policies": () => [policy({ activeRun: status === "awaiting_review" ? { id: runId, status } : null })],
    "POST /sync/policies/*/runs": () => {
      starts += 1;
      status = "awaiting_review";
      return apiError(409, "synchronization_changed", "Run in progress");
    },
    "GET /sync/runs/*": () => runDetail({ run: { status, trigger: "source_change", writeCount: 1 } }),
    "POST /sync/runs/*/cancel": () => {
      status = "cancelled";
    },
  });
  await page.goto("/synchronization");
  const preview = page.getByRole("button", { name: "Preview", exact: true });
  const dialog = page.getByRole("dialog");
  await preview.click();
  await expect(dialog.getByText("Awaiting review")).toBeVisible();
  await dialog.getByRole("button", { name: "Close run" }).click();
  await page.getByRole("button", { name: "Review changes" }).click();
  await dialog.getByRole("button", { name: "Cancel run" }).click();
  await expect(dialog.getByText("Cancelled", { exact: true })).toBeVisible();
  await dialog.getByRole("button", { name: "Close run" }).click();
  await expect(preview).toBeVisible();
  expect(starts).toBe(1);
});

test("a removed entry needs its own confirmation and can be undone afterwards", async ({ page }) => {
  const removal = write({ id: "remove", document: { operation: "remove", origin: "recovery" } });
  let confirmed = false;
  await mockApi(page, {
    "GET /sync/runs/*": runDetail({
      run: { trigger: "recovery", writeCount: 1 },
      impact: { pending: 1, entryRemovals: 1 },
      writes: [removal],
    }),
    "POST /sync/runs/*/review": ({ body }) => {
      expect(body).toEqual({
        reviewToken: "review-token",
        writes: ["remove"],
        decision: { action: "confirm_removal" },
      });
      confirmed = true;
      return runDetail({ run: { status: "completed", writeCount: 1 }, writes: [{ ...removal, status: "applied" }] });
    },
  });
  await page.goto(`/synchronization?run=${runId}`);
  await expect(page.getByRole("button", { name: "Approve all changes" })).toBeDisabled();
  await page.getByRole("button", { name: "Review removal" }).click();
  expect(confirmed).toBe(false);
  await page.getByRole("button", { name: "Confirm removal" }).click();
  await page.getByText("Undo changes", { exact: true }).click();
  await expect(page.getByRole("button", { name: "Preview undo" })).toBeVisible();
});

test("a linked run closes when its policy is edited", async ({ page }) => {
  await mockApi(page, {
    "GET /sync/policies": [policy()],
    "GET /sync/runs/*": runDetail({ run: { findingCount: 1 } }),
    "GET /sync/findings": {
      groups: [{ id: "gaps", runId, runName: "Library merge", policyId, createdAt: 0, kind: "progress_gap", count: 1 }],
      nextCursor: null,
    },
    "GET /sync/findings/*/items": { items: [{ position: 1, title: "First light" }], nextCursor: null },
  });
  await page.goto(`/synchronization?run=${runId}`);
  const dialog = page.getByRole("dialog", { name: "Library merge" });
  await dialog.getByRole("button", { name: /Progress gaps/ }).click();
  await dialog.getByRole("button", { name: "Edit policy" }).click();
  await expect(dialog).toBeHidden();
  await expect(page).toHaveURL(/\/synchronization$/);
  await expect(page.getByRole("textbox", { name: "Policy name" })).toHaveValue("Library merge");
});
