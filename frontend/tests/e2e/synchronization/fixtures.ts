import type { Policy } from "#/lib/api/generated/client.ts";
import { sourceId } from "#tests/support/api.ts";

export const destination = "22222222-3333-4444-5555-666666666666";
export const secondSource = "aaaaaaaa-1111-4444-8888-000000000001";
export const mainLibrary = "Main library";
export const backupLibrary = "Backup library";
export const archiveLibrary = "Archive library";
export const trackingLibrary = "Tracking library";

export const policy: Policy = {
  id: "22222222-2222-3333-3333-444444444444",
  revision: 2,
  draft: {
    enabled: true,
    name: "Library merge",
    review: true,
    schedule: { kind: "manual" },
    request: { sources: [sourceId], destinations: [destination], progressCounting: "contiguous" },
  },
};
