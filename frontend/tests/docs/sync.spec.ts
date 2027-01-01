import { mkdir } from "node:fs/promises";
import type { FieldValue, WriteDetail } from "#/lib/api/generated/client.ts";
import { mockApi } from "#tests/support/api.ts";
import { expect, test, type Page } from "#tests/support/app.ts";
import { catalogEntry, catalogPage, libraryPage, noArtwork } from "#tests/support/catalog.ts";
import { connection, library, libraryId, profile, scan } from "#tests/support/connections.ts";
import { destinationId, policy, runDetail } from "#tests/support/synchronization.ts";

const output = "../.cache/docs-media";
const now = Date.parse("2026-04-09T18:25:00Z");
const series = [
  "Harbor Lights",
  "High Water",
  "Solstice",
  "A Quiet Orbit",
  "Night Train",
  "Paper Sky",
  "Northstar",
  "After the Rain",
  "The Cartographers",
  "Golden Orchard",
];
const connections = [
  connection({
    displayName: "Living room",
    providerId: "dev.trakkin.jellyfin",
    libraries: [library({ displayName: "TV Shows" })],
  }),
  connection({
    id: "ani",
    displayName: "AniList",
    providerId: "dev.trakkin.anilist",
    libraries: [library({ id: destinationId, displayName: "Anime" })],
  }),
];
const saved = policy();
saved.draft.name = "Living room to my anime list";
saved.draft.enabled = false;
saved.draft.route.channels = [{ channel: "progress", resolver: "union" }];

function episodes(value: number): FieldValue {
  return { field: { kind: "progress", axis: "episode" }, value: { kind: "count", value } };
}

const write: WriteDetail = {
  id: "progress",
  artwork: noArtwork,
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
    itemKey: "harbor",
    operation: "update",
    origin: "policy",
    references: [],
    title: series[0],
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
});

test("browse the source library", async ({ page }) => {
  const entries = series.map((title, index) =>
    catalogEntry(title, String(index), true, {
      ...noArtwork,
      portrait: "/covers/" + index,
    }),
  );
  await page.route("**/covers/*", async (route) => {
    const index = Number(route.request().url().split("/").at(-1));
    await route.fulfill({ contentType: "image/svg+xml", body: poster(index) });
  });
  await mockApi(page, {
    "GET /connections": connections,
    "GET /libraries/*/items": catalogPage(entries),
    "GET /libraries/*/scans/latest": scan({ itemCount: entries.length }),
  });
  await page.goto(libraryPage);
  await expect(page.getByText(series[0]).first()).toBeVisible();
  await capture(page, "catalog");
});

test("set the direction and preview episode progress", async ({ page }) => {
  const rating = { field: { kind: "rating" }, writable: true, clearable: true } as const;
  const destination = profile([rating, { field: episodes(0).field, writable: true, clearable: false }]);
  destination.capabilityProfiles[0].creatable = true;
  await mockApi(page, {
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
  await dialog.getByRole("button", { name: series[0] }).click();
  await expect(dialog.getByRole("button", { name: "Approve all changes", exact: true })).toBeEnabled();
  await page.setViewportSize({ width: 980, height: 490 });
  await capture(page, "preview");
});

// Original covers keep the demo library independent of artwork services.
function poster(index: number) {
  const hue = (index * 143 + 202) % 360;
  const sky = (hue + 65) % 360;
  const layers = [0, 1, 2, 3].map((layer) => {
    const y = 175 + layer * 34;
    const ridge = Array.from({ length: 11 }, (_, i) =>
      [i * 20, Math.round(y + Math.sin(i * 0.75 + index + layer * 2) * 26 + Math.sin(i * 2 + index) * 8)].join(","),
    );
    return `<polygon fill="hsl(${hue},46%,${41 - layer * 10}%)" points="0,300 ${ridge.join(" ")} 200,300"/>`;
  });
  return `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300">
    <linearGradient id="sky" x2="0" y2="1">
      <stop stop-color="hsl(${hue},60%,15%)"/>
      <stop offset=".6" stop-color="hsl(${sky},85%,75%)"/>
    </linearGradient>
    <rect width="200" height="300" fill="url(#sky)"/>
    <circle cx="${48 + ((index * 47) % 104)}" cy="${124 + ((index * 23) % 42)}" r="${25 + ((index * 17) % 36)}" fill="#fff0c6"/>
    ${layers.join("")}
    <text x="100" y="44" text-anchor="middle" font-family="sans-serif" font-size="13" letter-spacing="1" fill="white">${series[index].toUpperCase()}</text>
  </svg>`;
}
