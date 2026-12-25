import { coverage, relations } from "@trakkin/mapping-editor";
import type { MappingCatalogItem, MappingResult } from "#/lib/api/generated/client.ts";

export type MappingSide = { reference: string; title: string; coverage: string; item?: MappingCatalogItem };

export function mappingSides({ form, catalogItems }: MappingResult) {
  return [form.left, form.right].map(({ selections }) => {
    const references = [...new Set(selections.map(({ reference }) => reference))];
    return references.map((reference): MappingSide => {
      const item = catalogItems.find((match) => match.reference === reference);
      return {
        reference,
        title: (item?.direct && item.title) || reference,
        coverage: selections
          .filter((selection) => selection.reference === reference)
          .map(coverage)
          .join(", "),
        item,
      };
    });
  });
}

export function relationLabel(operator: string) {
  return relations.find(({ value }) => value === operator)?.label ?? operator;
}
