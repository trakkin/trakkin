import { mkdir, writeFile } from "node:fs/promises";
import type { Locator } from "@playwright/test";
import type { Activity, FieldValue, Finding, WriteDetail } from "#/lib/api/generated/client.ts";
import { mockApi } from "#tests/support/api.ts";
import { expect, test, type Page } from "#tests/support/app.ts";
import { catalogEntry, catalogPage, libraryPage, noArtwork } from "#tests/support/catalog.ts";
import { connection, library, libraryId, profile, scan } from "#tests/support/connections.ts";
import {
  gitSource,
  inspectMapping,
  localSource,
  mappingPage,
  mappingResult,
  sourceList,
  state,
} from "#tests/support/mappings.ts";
import { provider } from "#tests/support/providers.ts";
import { administrator, session } from "#tests/support/session.ts";
import { destinationId, policy, policyId, runDetail, runId } from "#tests/support/synchronization.ts";
import catalog from "../../../crates/trakkin-fixtures/src/catalog.json" with { type: "json" };
import providers from "../../../crates/trakkin-fixtures/src/providers.json" with { type: "json" };

const output = "../.cache/docs-media";
const now = Date.parse("2026-04-09T18:25:00Z");
const elias = { ...administrator, name: "Elias" };
const viewer = session({ user: elias });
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

function anime(index: number) {
  const show = series[index];
  if (!("anilist" in show) || !show.tmdb) throw new Error("Missing catalog IDs for " + show.title);
  return show;
}

function progress(index: number, before: number, after: number): WriteDetail {
  const show = anime(index);
  return {
    id: String(index),
    artwork: artwork(index),
    attempts: 0,
    position: [],
    sourcePosition: [],
    status: "review",
    undated: false,
    document: {
      before: [episodes(before)],
      contributors: [{ source: libraryId, itemKey: String(index), rounded: false, observation: episodes(after) }],
      derivedStatus: false,
      destination: destinationId,
      effects: [],
      fields: [episodes(after)],
      interpretation: "progress",
      itemKey: String(index),
      operation: "update",
      origin: "policy",
      references: ["co.anilist://media/" + show.anilist],
      title: show.title,
    },
  };
}

const findings: Finding[] = (["no_destination_match", "entry_creation_disabled", "locked"] as const).map((kind) => ({
  id: kind,
  runId,
  policyId,
  runName: saved.draft.name,
  createdAt: now,
  kind,
  libraryId,
  count: 1,
}));
const preview = runDetail({
  run: { name: saved.draft.name, status: "previewed", writeCount: 3, findingCount: findings.length, createdAt: now },
  impact: { pending: 3 },
  route: saved.draft.route,
  writes: [progress(0, 5, 8), progress(2, 11, 12), progress(6, 3, 6)],
});

type Marker = [Locator, "left" | "right" | "above" | "below"];

async function bounds(locator: Locator) {
  const box = await locator.boundingBox();
  if (!box) throw new Error("Missing control in screenshot: " + locator.toString());
  return box;
}

async function capture(page: Page, name: string, markers: Marker[] = [], frame?: [Locator, Locator]) {
  await page.evaluate(async () => {
    await document.fonts.ready;
    await Promise.all(Array.from(document.images, (image) => image.decode()));
  });
  const path = output + "/" + name;
  const viewport = page.viewportSize();
  if (!viewport) throw new Error("Capture needs a fixed viewport");
  let clip = { x: 0, y: 0, ...viewport };
  if (frame) {
    const start = await bounds(frame[0]);
    const end = await bounds(frame[1]);
    clip = { ...start, height: end.y + end.height - start.y };
  }
  await page.screenshot({ path: path + ".png", animations: "disabled", clip });
  if (!markers.length) return;
  const points = [];
  for (const [locator, side] of markers) {
    const box = await bounds(locator);
    const x = box.x - clip.x + (side === "left" ? -22 : side === "right" ? box.width + 22 : box.width / 2);
    const y = box.y - clip.y + (side === "above" ? -22 : side === "below" ? box.height + 22 : box.height / 2);
    expect(x).toBeGreaterThan(0);
    expect(x).toBeLessThan(clip.width);
    expect(y).toBeGreaterThan(0);
    expect(y).toBeLessThan(clip.height);
    points.push({ x: (100 * x) / clip.width, y: (100 * y) / clip.height });
  }
  await writeFile(path + ".json", JSON.stringify(points));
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
    "GET /sync/findings": { groups: findings, nextCursor: null },
    "GET /sync/findings/*/items": {
      items: [{ position: 1, title: series[4].title, itemKey: "4", reference: "org.themoviedb://tv/88803" }],
      nextCursor: null,
    },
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
  await page.setViewportSize({ width: 970, height: 690 });
  await capture(page, "preview");
  await dialog.getByRole("tab", { name: /Findings/ }).click();
  await dialog.getByRole("button", { name: /No destination match/ }).click();
  await expect(dialog.getByRole("button", { name: "Map item" })).toBeVisible();
  await page.setViewportSize({ width: 970, height: 850 });
  await capture(page, "findings");
});

test("choose libraries and set a scan schedule", async ({ page }) => {
  const plex = providers["dev.trakkin.plex"];
  const server = connection({
    providerId: registry + "/dev.trakkin.plex",
    providerName: plex.name,
    providerIcon: plex.icon,
    displayName: "Plex",
    libraries: ["TV Shows", "Movies", "Music"].map((displayName, index) =>
      library({
        displayName,
        id: index ? String(index) : libraryId,
        accountDisplayName: elias.name,
        included: index !== 2,
        kind: { namespace: "dev.trakkin.plex", name: ["show", "movie", "artist"][index] },
      }),
    ),
    checks: { automatic: true, timer: "0 3 * * *" },
  });
  await mockApi(page, {
    "GET /auth/session": viewer,
    "GET /providers": [
      provider({
        providerId: server.providerId,
        sourceId: registry,
        name: plex.name,
        icon: plex.icon,
        description: plex.description,
      }),
    ],
    "GET /connections": [server, connections[1]],
    "GET /libraries/*/scans/latest": scan({ itemCount: 386, lastCompleteAt: now - 180000 }),
    "GET /libraries/*/profile": profile([], { follow: "asks for new plays every 45 seconds", callbacks: true }),
    "GET /connections/*/callback-endpoint": {
      path: "https://trakkin.example.org/callbacks/v1/81e395b1-0396-463c-aca7-9f509fa502fe",
    },
  });
  await page.setViewportSize({ width: 1240, height: 670 });
  await page.goto("/integrations/connections");
  await page.getByRole("button", { name: "Expand Plex" }).first().click();
  const region = page.getByRole("region", { name: "Connection libraries" });
  await expect(region.getByRole("button", { name: "Scan all" })).toBeEnabled();
  await capture(page, "connections", [
    [region.getByRole("checkbox", { name: /Include TV Shows/ }), "left"],
    [region.getByRole("button", { name: "Scan all" }), "above"],
    [region.getByRole("button", { name: "Discover", exact: true }), "above"],
  ]);
  await page.setViewportSize({ width: 1280, height: 840 });
  await page.getByRole("tab", { name: "Settings and account" }).click();
  const callback = page.getByLabel("Provider callback URL");
  await expect(callback).toBeVisible();
  await capture(
    page,
    "scans",
    [
      [page.getByRole("checkbox", { name: "Automatic scanning" }), "left"],
      [page.locator("label").filter({ hasText: "Timer" }), "left"],
      [page.getByRole("button", { name: "Copy callback URL" }), "left"],
    ],
    [page.getByRole("form", { name: "Check for changes" }), page.getByRole("region", { name: "Provider callbacks" })],
  );
});

test("create the first administrator", async ({ page }) => {
  await mockApi(page, {
    "GET /auth/session": session({ user: null, setupRequired: true, password: false, canDisableAuthentication: true }),
    "POST /auth/setup/verify": undefined,
  });
  await page.setViewportSize({ width: 780, height: 680 });
  await page.goto("/activity");
  await page.getByLabel("Setup code").fill("example");
  await page.getByRole("button", { name: "Continue", exact: true }).click();
  await page.getByLabel("Username").fill(elias.name);
  await page.getByLabel("Password", { exact: true }).focus();
  await capture(page, "setup");
});

test("manage local users", async ({ page }) => {
  const owner = { ...elias, activeSessions: 1, disabled: false, oidc: false, password: true };
  await mockApi(page, {
    "GET /auth/session": viewer,
    "GET /users": [owner, { ...owner, id: "member", name: "Sam", admin: false, activeSessions: 0 }],
  });
  await page.setViewportSize({ width: 1160, height: 510 });
  await page.goto("/admin/users");
  await expect(page.getByText("Sam", { exact: true })).toBeVisible();
  await capture(page, "users");
});

test("inspect an observed change", async ({ page }) => {
  const events: Activity[] = series.slice(0, 6).map(({ title }, index) => ({
    id: String(index),
    kind: "change",
    status: "observed",
    title,
    occurredAt: now - (index + 1) * 1800000,
    libraryId,
    libraryName: "TV Shows",
    connectionId: connections[0].id,
    connectionName: "Living room",
    itemKey: String(index),
    artwork: artwork(index),
    providerIcon: connections[0].providerIcon,
  }));
  await mockApi(page, {
    "GET /auth/session": viewer,
    "GET /connections": connections,
    "GET /activity": { events, nextCursor: null },
    "GET /activity/*": {
      event: events[0],
      evidence: {
        kind: "change",
        data: {
          previousTracking: true,
          tracking: true,
          fields: [{ before: episodes(5), after: episodes(8) }],
        },
      },
    },
  });
  await page.setViewportSize({ width: 990, height: 530 });
  await page.goto("/activity");
  await page.getByRole("button", { name: "View activity: " + series[0].title }).click();
  await expect(page.getByRole("region", { name: "Observed changes" })).toBeVisible();
  await capture(page, "activity");
});

test("compare two catalog references", async ({ page }) => {
  const items = [0, 2, 4, 6].map((index) => {
    const show = anime(index);
    const left = "co.anilist://media/" + show.anilist;
    const right = "org.themoviedb://tv/" + show.tmdb;
    const item = mappingResult(String(index), left + " <=> " + right, ["video"]);
    item.catalogItems = connections.map(({ id, displayName, libraries }, side) => ({
      reference: side ? left : right,
      direct: true,
      connectionId: id,
      libraryId: libraries[0].id,
      connectionName: displayName,
      libraryName: libraries[0].displayName,
      itemKey: String(index),
      title: show.title,
      artwork: artwork(index),
    }));
    return item;
  });
  const video = gitSource({
    id: "video",
    displayName: "Trakkin Video",
    branch: "v1",
    url: "https://github.com/trakkin/trakkin-mappings-video.git",
  });
  await mockApi(page, {
    "GET /auth/session": viewer,
    "GET /connections": connections,
    "GET /mappings/state": state(items),
    "GET /mappings": mappingPage(items),
    "GET /mapping-sources": sourceList([localSource, video]),
    "GET /libraries/*/items/*": {
      ...catalogEntry(series[0].title, "0", true, artwork(0)).item,
      metadata: { year: { label: "Year", values: [{ kind: "integer", value: 2024 }] } },
    },
  });
  await page.setViewportSize({ width: 1180, height: 640 });
  await page.goto("/mappings");
  const comparison = await inspectMapping(page, series[0].title);
  await expect(comparison).toContainText("AniList");
  await capture(page, "mapping");
});
