import type { PolicyResponse } from "$/lib/api/generated/client";
import { sourceId } from "$tests/support/api";

export const destination = "22222222-3333-4444-5555-666666666666";
export const mainLibrary = "Main library";
export const trackingLibrary = "Tracking library";

export const policy: PolicyResponse = {
  id: "22222222-2222-3333-3333-444444444444",
  displayName: "Library merge",
  source: { id: sourceId, name: mainLibrary },
  destination: { id: destination, name: trackingLibrary },
  intervalMinutes: null,
  nextRunAt: null,
  requiresReview: true,
};
