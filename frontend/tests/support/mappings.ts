import { expect, type Locator, type Page } from "@playwright/test";
import type {
  CheckMappingRequest,
  ExpressionForm,
  MappingCheck,
  MappingEntry,
  MappingPage,
  MappingResult,
  MappingSourceResponse as MappingSource,
  PredicateForm,
  SelectionForm,
} from "#/lib/api/generated/client.ts";
import { inspector } from "#tests/support/app.ts";

export const fingerprint = "e".repeat(64);
export const original = "example.identities://title/tt0133093 <=> example.registry://movie/603";
export const corrected = "example.identities://title/tt0133093 <=> example.registry://movie/604";

export const localSource: MappingSource = {
  id: "local",
  priority: 0,
  displayName: "Local",
  kind: "local",
  enabled: true,
  cachedRecords: "2",
  consecutiveFailures: 0,
};

export function gitSource(overrides: Partial<MappingSource> = {}): MappingSource {
  return {
    ...localSource,
    id: "mirror",
    priority: 1,
    displayName: "My mirror",
    kind: "git",
    url: "https://example.com/mappings.git",
    branch: "main",
    intervalMinutes: 60,
    revision: "a".repeat(40),
    ...overrides,
  };
}

export function sourceList(sources: MappingSource[], revision = fingerprint) {
  return { fingerprint: revision, sources };
}

export const claim = (
  id: string,
  statement: string,
  sources = ["community"],
  metadata: string[] = [],
): MappingResult => {
  const [left, right = ""] = statement.split(" <=> ");
  return {
    claimId: id,
    canonicalStatement: statement,
    canonicalRecord: `${[...metadata, statement].join("\n")}\n`,
    form: { operator: "<=>", left: expression(left), right: expression(right) },
    metadata,
    rejected: false,
    sources,
    selectedSource: sources[0],
    catalogItems: [],
  };
};
export const state = (items: MappingResult[], revision = fingerprint) => ({
  fingerprint: revision,
  records: String(items.length),
  active: String(items.filter((item) => !item.rejected).length),
  rejected: String(items.filter((item) => item.rejected).length),
});

export function mappingPage(items: MappingResult[], revision = fingerprint): MappingPage {
  return { ...state(items, revision), items, nextCursor: null };
}

const scalar = (value: string) => (/^[\w.:/%+-]+$/.test(value) ? value : JSON.stringify(value));
const selection = (reference: string): SelectionForm => ({
  reference,
  target: "",
  predicates: [],
  start: "",
  end: "",
  weight: "",
});

const expression = (text: string): ExpressionForm => {
  const references = text.replace(/^\[|\]$/g, "").split(",");
  return { mode: references.length > 1 ? "ordered" : "single", selections: references.map(selection) };
};

function value(item: PredicateForm) {
  if (item.kind === "exact") return scalar(item.value);
  if (item.kind === "range") return `${scalar(item.lower)}..${item.upper ? scalar(item.upper) : ""}`;
  return `{${item.values.map(scalar).join(", ")}}`;
}

function selector({ reference, target, predicates }: SelectionForm) {
  const values = predicates.map((item) => `${item.name}=${value(item)}`);
  return target ? `${scalar(reference)} :: ${target}(${values.join(", ")})` : scalar(reference);
}

export function checked({ text, form }: CheckMappingRequest, entries: Record<string, MappingEntry> = {}): MappingCheck {
  const lines = text.split("\n").filter((line) => line.trim());
  const notes = lines.filter((line) => line.startsWith("#"));
  const statements = lines.filter((line) => !line.startsWith("#"));
  if (form) {
    const statement = `${selector(form.left.selections[0])} ${form.operator} ${selector(form.right.selections[0])}`;
    return { record: [...notes, statement, ""].join("\n"), form, entries, diagnostics: [] };
  }
  const [left, right] = statements.length === 1 ? statements[0].split(" <=> ") : [];
  return {
    record: `${text.trimEnd()}\n`,
    form: right
      ? {
          operator: "<=>",
          left: expression(left),
          right: expression(right),
        }
      : null,
    entries,
    diagnostics: [],
  };
}

export async function pickEntry(choose: Locator, reference: string) {
  await choose.click();
  const picker = choose.page().getByRole("dialog", { name: "Choose an entry" });
  await picker.getByRole("combobox", { name: "Search catalog" }).fill(reference);
  await picker.getByRole("option", { name: reference.replaceAll('"', "").trim() }).click();
  await expect(picker).toHaveCount(0);
}

export async function inspectMapping(page: Page, reference: string) {
  await page.getByRole("list", { name: "Mapping claims" }).getByRole("button", { name: reference }).click();
  return inspector(page, "Mapping");
}
