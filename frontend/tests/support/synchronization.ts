import type { Policy, Run, RunDetail } from "#/lib/api/generated/client.ts";
import { libraryId } from "#tests/support/connections.ts";

export const destinationId = "22222222-3333-4444-5555-666666666666";
export const policyId = "22222222-2222-3333-3333-444444444444";
export const runId = "44444444-4444-4444-4444-444444444444";

export function policy(overrides: Partial<Policy> = {}): Policy {
  return {
    id: policyId,
    revision: 2,
    draft: {
      enabled: true,
      name: "Library merge",
      review: true,
      request: { sources: [libraryId], destinations: [destinationId], progressCounting: "contiguous" },
    },
    ...overrides,
  };
}

export function run(overrides: Partial<Run> = {}): Run {
  return {
    id: runId,
    name: "Library merge",
    policyId,
    reviewToken: "review-token",
    status: "awaiting_review",
    trigger: "manual",
    createdAt: 0,
    findingCount: 0,
    writeCount: 0,
    ...overrides,
  };
}

type Detail = Partial<Omit<RunDetail, "impact" | "run">> & {
  impact?: Partial<RunDetail["impact"]>;
  run?: Partial<Run>;
};

export function runDetail({ impact, run: overrides, ...detail }: Detail = {}): RunDetail {
  return {
    run: run(overrides),
    impact: {
      pending: 0,
      entries: 0,
      clearances: 0,
      ratingChanges: 0,
      statusChanges: 0,
      completionChanges: 0,
      listRemovals: 0,
      entryRemovals: 0,
      noteChanges: 0,
      history: 0,
      undated: 0,
      ...impact,
    },
    writes: [],
    ...detail,
  };
}
