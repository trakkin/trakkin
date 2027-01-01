import type { FindingKind } from "#/lib/api/generated/client.ts";

type FindingInfo = {
  category: "attention" | "skipped" | "information";
  label: string;
  guidance: string;
  action?: "sources" | "policy" | "connections" | "mappings";
};

export const findingInfo: Record<FindingKind, FindingInfo> = {
  no_destination_match: {
    category: "attention",
    label: "No destination match",
    guidance: "Check the match for each title before running the policy again.",
    action: "sources",
  },
  conflict: {
    category: "attention",
    label: "Conflicting observations",
    guidance: "The sources disagree. Check their values and the priority order in the policy.",
    action: "policy",
  },
  destination_unavailable: {
    category: "attention",
    label: "Destination unavailable",
    guidance: "Check the destination connection and whether the library is still selected.",
    action: "connections",
  },
  lookup_failed: {
    category: "attention",
    label: "Destination lookup failed",
    guidance: "Trakkin couldn't look up these titles. Check the connection and try another preview.",
    action: "connections",
  },
  mapping_diagnostic: {
    category: "attention",
    label: "Mapping issues",
    guidance: "Resolve the conflicting mappings, then preview again. Approving changes won't resolve the conflict.",
    action: "mappings",
  },
  identifier_conflict: {
    category: "attention",
    label: "Conflicting identifiers",
    guidance: "The identifiers point to different titles. Check the item and its mappings.",
    action: "mappings",
  },
  planning_failed: {
    category: "attention",
    label: "Planning failed",
    guidance: "Trakkin couldn't finish planning these changes. Check the details and preview again.",
  },
  unsupported_direction: {
    category: "skipped",
    label: "Unsupported direction",
    guidance: "The selected services can't transfer these values in this direction.",
    action: "policy",
  },
  safeguard: {
    category: "skipped",
    label: "Blocked by safeguards",
    guidance:
      "The policy held back these changes to protect existing data. Review the details before changing the policy.",
    action: "policy",
  },
  entry_creation_disabled: {
    category: "skipped",
    label: "Not in the destination library",
    guidance: "The policy only updates existing titles. Enable Create missing entries to add these titles.",
    action: "policy",
  },
  unsupported_field: {
    category: "skipped",
    label: "Unsupported changes",
    guidance: "The destination can't accept these values. Other fields can still sync.",
    action: "policy",
  },
  history_unsupported: {
    category: "skipped",
    label: "History not supported",
    guidance: "These libraries can't transfer this history. Progress can still sync separately.",
    action: "policy",
  },
  locked: {
    category: "information",
    label: "Locked fields",
    guidance: "Trakkin kept the destination values. Review the locks in Catalog.",
  },
  progress_gap: {
    category: "information",
    label: "Progress gaps",
    guidance: "Some progress is missing. Check how the policy counts completed items.",
    action: "policy",
  },
  precedence_fallback: {
    category: "information",
    label: "Used source order instead of timestamps",
    guidance: "Trakkin used the policy's source order because it couldn't compare the update times.",
    action: "policy",
  },
};
