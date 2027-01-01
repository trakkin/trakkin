import assert from "node:assert/strict";
import { test } from "node:test";
import { providerChoices } from "#/lib/presentation/providers.ts";

test("provider choices are the installed ones and the newest stable release of the others", () => {
  const installed = {
    sourceId: "repo",
    providerId: "repo/org.example.media",
    name: " Media Service ",
    version: "1.0.0",
  };
  const available = "repo/org.example.external-library";
  const unlisted = { providerId: "gone/org.example.catalog", name: null, version: "2.0.0" };
  const choices = providerChoices(
    [installed, unlisted],
    [
      {
        id: "repo",
        availableProviders: [
          { providerId: installed.providerId, versions: ["2.0.0"] },
          { providerId: available, versions: ["2.0.0-rc.1", "1.10.0", "1.9.0"] },
          { providerId: "repo/org.example.unreleased", versions: ["1.0.0-rc.1"] },
        ],
      },
      {
        id: "revoked",
        revokedAt: Date.parse("2030-01-01"),
        availableProviders: [{ providerId: "revoked/org.example.media", versions: ["1.0.0"] }],
      },
    ],
  );
  assert.deepEqual(choices, [
    { value: installed.providerId, name: "Media Service", label: "Media Service 1.0.0" },
    { value: unlisted.providerId, name: "org.example.catalog", label: "org.example.catalog 2.0.0" },
    {
      value: available,
      name: "org.example.external-library",
      label: "org.example.external-library",
      installation: { sourceId: "repo", version: "1.10.0" },
    },
  ]);
});
