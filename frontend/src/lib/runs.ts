import type { RunStatus, WriteStatus } from "$/lib/api/generated/client";

export const runStatus: Record<RunStatus, string> = {
  queued: "Waiting",
  planning: "Comparing",
  awaiting_review: "Needs a review",
  applying: "Writing",
  completed: "Finished",
  failed: "Failed",
  cancelled: "Cancelled",
};

export const writeStatus: Record<WriteStatus, string> = {
  review: "Planned",
  queued: "Waiting",
  writing: "Writing",
  applied: "Written",
  unchanged: "Already done",
  skipped: "Left out",
  failed: "Failed",
  cancelled: "Cancelled",
};
