import { mkdir } from "node:fs/promises";
import type { FieldValue, WriteDetail } from "#/lib/api/generated/client.ts";
import { mockApi } from "#tests/support/api.ts";
import { expect, test, type Page } from "#tests/support/app.ts";
import { catalogEntry, catalogPage, libraryPage, noArtwork } from "#tests/support/catalog.ts";
import { connection, library, libraryId, profile, scan } from "#tests/support/connections.ts";
import { administrator, session } from "#tests/support/session.ts";
import { destinationId, policy, runDetail } from "#tests/support/synchronization.ts";
import catalog from "../../../crates/trakkin-fixtures/src/catalog.json" with { type: "json" };
import providers from "../../../crates/trakkin-fixtures/src/providers.json" with { type: "json" };

const output = "../.cache/docs-media";
const now = Date.parse("2026-04-09T18:25:00Z");
const viewer = session({ user: { ...administrator, name: "Elias" } });
const shows = [...catalog.anime, ...catalog.video.filter((entry) => entry.kind === "series")];
const series = [
  "Delicious in Dungeon",
  "Severance",
  "Cowboy Bebop",
  "Arcane",
  "Vinland Saga",
  "The Last of Us",
  "Steins;Gate",
  "Dark",
  "The Case Study of Vanitas",
  "Breaking Bad",
].map((title) => {
  const entry = shows.find((show) => show.title === title);
  if (!entry) throw new Error("Missing demo series: " + title);
  return entry;
});
const artwork = (index: number) => ({ ...noArtwork, portrait: "/covers/" + index });

const registry = "714f3570-8870-4c39-a621-27fb1307b610";
const connections = [
  connection({
    displayName: "Living room",
    providerId: registry + "/dev.trakkin.jellyfin",
    providerIcon: providers["dev.trakkin.jellyfin"].icon,
    libraries: [library({ displayName: "TV Shows", accountDisplayName: "Elias" })],
  }),
  connection({
    id: "ani",
    displayName: "AniList",
    providerId: registry + "/dev.trakkin.anilist",
    providerIcon: providers["dev.trakkin.anilist"].icon,
    libraries: [library({ id: destinationId, displayName: "Anime", accountDisplayName: "Elias" })],
  }),
];
const saved = policy();
saved.draft.name = "Living room to AniList";
saved.draft.enabled = false;
saved.draft.route.channels = [{ channel: "progress", resolver: "union" }];

function episodes(value: number): FieldValue {
  return { field: { kind: "progress", axis: "episode" }, value: { kind: "count", value } };
}

const write: WriteDetail = {
  id: "progress",
  artwork: artwork(0),
  attempts: 0,
  position: [],
  sourcePosition: [],
  status: "review",
  undated: false,
  document: {
    before: [episodes(5)],
    contributors: [],
    derivedStatus: false,
    destination: destinationId,
    effects: [],
    fields: [episodes(8)],
    interpretation: "progress",
    itemKey: "0",
    operation: "update",
    origin: "policy",
    references: ["co.anilist://media/153518"],
    title: series[0].title,
  },
};
const preview = runDetail({
  run: { name: saved.draft.name, status: "previewed", writeCount: 1, createdAt: now },
  impact: { pending: 1, entries: 1 },
  route: saved.draft.route,
  writes: [write],
});

async function capture(page: Page, name: string) {
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode()));
  });
  await page.screenshot({ path: output + "/" + name + ".png", animations: "disabled" });
}

test.beforeEach(async ({ page }) => {
  await mkdir(output, { recursive: true });
  await page.clock.setFixedTime(now);
  await page.route("**/covers/*", async (route) => {
    const index = Number(route.request().url().split("/").at(-1));
    const response = await route.fetch({ url: series[index].image, maxRetries: 2 });
    await route.fulfill({ response });
  });
});

test("browse the source library", async ({ page }) => {
  const entries = series.map((show, index) => {
    const entry = catalogEntry(show.title, String(index), true, artwork(index));
    if (!show.tmdb) throw new Error("Missing TMDB ID for " + show.title);
    const reference = "org.themoviedb://tv/" + show.tmdb;
    entry.item.addresses = [{ kind: "reference", reference }];
    return entry;
  });
  await mockApi(page, {
    "GET /auth/session": viewer,
    "GET /connections": connections,
    "GET /libraries/*/items": catalogPage(entries),
    "GET /libraries/*/scans/latest": scan({ itemCount: entries.length }),
  });
  await page.goto(libraryPage);
  await expect(page.getByText(series[0].title).first()).toBeVisible();
  await capture(page, "catalog");
});

test("set the direction and preview episode progress", async ({ page }) => {
  const rating = { field: { kind: "rating" }, writable: true, clearable: true } as const;
  const destination = profile([rating, { field: episodes(0).field, writable: true, clearable: false }]);
  destination.capabilityProfiles[0].creatable = true;
  await mockApi(page, {
    "GET /auth/session": viewer,
    "GET /connections": connections,
    ["GET /libraries/" + libraryId + "/profile"]: profile([
      rating,
      { field: { kind: "completed" }, writable: true, clearable: false },
    ]),
    "GET /libraries/*/profile": destination,
    "GET /sync/policies": [saved],
    "POST /sync/policies/*/runs": preview,
    "GET /sync/runs/*": preview,
  });
  await page.goto("/synchronization");
  await page.getByRole("button", { name: "New policy" }).click();
  await page
    .getByRole("region", { name: "Read from" })
    .getByRole("checkbox", { name: /TV Shows/ })
    .click();
  await page.getByRole("region", { name: "Write to" }).getByRole("checkbox", { name: /Anime/ }).click();
  await expect(page.getByRole("checkbox", { name: "Sync progress", exact: true })).toBeEnabled();
  await page.getByRole("checkbox", { name: "Sync ratings", exact: true }).uncheck();
  await capture(page, "direction");
  await page.goto("/synchronization");
  await page.getByRole("button", { name: "Preview", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: saved.draft.name });
  await dialog.getByRole("button", { name: series[0].title }).click();
  await expect(dialog.getByRole("button", { name: "Approve all changes", exact: true })).toBeEnabled();
  await page.setViewportSize({ width: 980, height: 490 });
  await capture(page, "preview");
});
