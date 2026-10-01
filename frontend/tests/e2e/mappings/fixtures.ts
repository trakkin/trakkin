import type { MappingResult } from "$/lib/api/generated/client";

export const fingerprint = "e".repeat(64);
export const original = "example.identities://title/tt0133093 <=> example.registry://movie/603";
export const corrected = "example.identities://title/tt0133093 <=> example.registry://movie/604";
export const claim = (
  id: string,
  statement: string,
  sources = ["community"],
  metadata: string[] = [],
): MappingResult => {
  const [left, right] = statement.split(" <=> ");
  return {
    claimId: id,
    canonicalStatement: statement,
    canonicalRecord: `${[...metadata, statement].join("\n")}\n`,
    left,
    operator: "<=>",
    right,
    metadata,
    rejected: false,
    sources,
    selectedSource: sources[0] ?? null,
    inCatalog: false,
    catalogItems: [],
  };
};
export const state = (items: MappingResult[], revision = fingerprint) => ({
  fingerprint: revision,
  records: String(items.length),
  active: String(items.filter((item) => !item.rejected).length),
  rejected: String(items.filter((item) => item.rejected).length),
});
