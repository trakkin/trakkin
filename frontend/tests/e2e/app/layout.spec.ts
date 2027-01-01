import { mockApi } from "#tests/support/api.ts";
import { expect, test, type Page } from "#tests/support/app.ts";
import { catalogEntry, catalogPage, libraryPage, noArtwork } from "#tests/support/catalog.ts";
import { connection, library, openConnection, scan } from "#tests/support/connections.ts";
import { mappingResult, gitSource, localSource, mappingPage, sourceList, state } from "#tests/support/mappings.ts";
import { provider, providerSource } from "#tests/support/providers.ts";
import { administrator } from "#tests/support/session.ts";
import { policy, run, runDetail, runId } from "#tests/support/synchronization.ts";

const word = "Donaudampfschifffahrtsgesellschaft".repeat(4);
const sentence = "The Lighthouse at the End of the World and Other Stories. ".repeat(3);

async function expectToFit(page: Page, name: string) {
  // The shell hides what is too wide, so look at the containers that are only meant to scroll down.
  const wide = await page
    .locator("main, main .overflow-y-auto, [role=dialog], [role=dialog] .overflow-y-auto")
    .evaluateAll((nodes) =>
      nodes
        .filter((node) => node.scrollWidth > node.clientWidth)
        .map((node) => `${node.scrollWidth} > ${node.clientWidth}: ${node.getAttribute("class")}`),
    );
  expect.soft(wide, name).toEqual([]);
}

test("every page fits a phone, even with long names", { tag: "@mobile" }, async ({ page, isMobile }) => {
  test.skip(!isMobile, "Controls are only this large on a touch screen");
  const libraries = [library({ displayName: word }), library({ id: "second", displayName: sentence })];
  const mappings = [
    mappingResult("word", `example.registry://${word} <=> example.tracker://${word}`, ["local"]),
    mappingResult("sentence", "a://1 <=> b://1", ["mirror"], [`#@note ${sentence}`]),
  ];
  const event = {
    id: "event",
    kind: "scan",
    status: "failed",
    title: word,
    summary: sentence,
    occurredAt: 0,
    libraryName: word,
    connectionName: sentence,
    artwork: noArtwork,
    providerIcon: null,
  };
  const { draft, ...saved } = policy();
  const log = { cursor: "log", timestamp: "2030-01-02T03:04:05.123Z", level: "ERROR", target: word, spans: [] };
  await mockApi(page, {
    "GET /activity": { events: [event, { ...event, id: "second", title: sentence }] },
    "GET /activity/*": { event, evidence: { kind: "scan", data: { scanId: word, itemCount: 1 } } },
    "GET /admin/audit": {
      events: [{ id: 1, actor: word, action: sentence, target: word, resource: sentence, status: 200, occurredAt: 0 }],
      nextCursor: null,
    },
    "GET /admin/overview": {
      attention: [],
      releaseCheckFailed: false,
      pendingRestart: true,
      version: "1.0.0",
      uptimeSeconds: 3650,
      embedded: true,
      workers: 4,
      runningWorkers: 4,
    },
    "GET /connections": [
      connection({ libraries }),
      connection({
        id: "word",
        displayName: word,
        status: "unavailable",
        discoveryError: sentence,
        libraries,
      }),
    ],
    "GET /logs": { entries: [{ ...log, fields: { message: JSON.stringify(word) } }] },
    "GET /mappings": mappingPage(mappings),
    "GET /mapping-sources": sourceList([
      localSource,
      gitSource({ displayName: word, url: `https://example.com/${word}`, branch: word, lastError: sentence }),
    ]),
    "GET /mappings/state": state(mappings),
    "GET /provider-sources": [
      providerSource({ repositoryUrl: `https://registry.example/${word}`, lastError: sentence }),
    ],
    "GET /providers": [provider({ name: word, description: sentence, lastUpdateError: sentence })],
    "GET /libraries/*/items": catalogPage([catalogEntry(word, "word"), catalogEntry(sentence, "sentence", true)]),
    "GET /libraries/*/items/*": catalogEntry(word, "word").item,
    "GET /libraries/*/scans/latest": scan({ status: "failed", error: sentence }),
    "GET /sync/policies": [{ ...saved, draft: { ...draft, name: word } }],
    "GET /sync/runs": { runs: [run({ name: word }), run({ id: "second", name: sentence })] },
    "GET /sync/runs/*": runDetail({ run: { name: word } }),
    "GET /users": [
      { ...administrator, name: word, password: true, oidc: true, disabled: false, activeSessions: 2 },
      { ...administrator, id: "second", name: sentence, admin: false, password: true, disabled: true },
    ],
  });
  await page.setViewportSize({ width: 360, height: 740 });
  const names = page.getByText(word).or(page.getByText(sentence.trim()));
  for (const [path, content] of [
    ["/activity", names],
    ["/catalog", names],
    [libraryPage, names],
    [`${libraryPage}&entry=word`, page.getByRole("dialog").getByText(word)],
    ["/synchronization", names],
    ["/synchronization?create=1", names],
    [`/synchronization?run=${runId}`, page.getByRole("dialog").getByText(word)],
    ["/integrations/connections", names],
    ["/integrations/connections?create=1", names],
    ["/integrations/providers", names],
    ["/integrations/sources?create=1", names],
    ["/mappings?catalog=false", names],
    ["/mappings?create=1", page.getByRole("dialog").getByText("Choose an entry")],
    ["/mappings/sources", names],
    ["/admin", page.getByText("4 of 4 running")],
    ["/admin/configuration", page.getByLabel("Session lifetime")],
    ["/admin/users", names],
    ["/admin/audit", names],
    ["/admin/logs", names],
  ] as const) {
    await page.goto(path);
    await expect(content.filter({ visible: true }).first(), path).toBeVisible();
    await expectToFit(page, path);
  }
  for (const tab of ["Libraries", "Settings and account"]) {
    await openConnection(page, tab);
    await expectToFit(page, tab);
  }
  await page.goto("/activity");
  await page.getByRole("button", { name: `View activity: ${word}` }).click();
  await expect(page.getByRole("dialog").getByText("1 item scanned")).toBeVisible();
  await expectToFit(page, "Activity details");
});
