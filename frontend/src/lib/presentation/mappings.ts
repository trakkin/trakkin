import { coverage } from "@trakkin/mapping-editor";
import type { ArtworkImage } from "@trakkin/svelte";
import type { MappingCatalogItem, MappingResult } from "#/lib/api/generated/client.ts";
import { artworkImages } from "#/lib/presentation/artwork.ts";

export type MappingSide = {
  reference: string;
  title: string;
  images: ArtworkImage[];
  coverage: string;
  item?: MappingCatalogItem;
};

export function mappingSides({ form, catalogItems }: MappingResult) {
  return [form.left, form.right].map(({ selections }) => {
    const references = [...new Set(selections.map(({ reference }) => reference))];
    return references.map((reference): MappingSide => {
      const item = catalogItems.find((match) => match.reference === reference);
      return {
        reference,
        title: (item?.direct && item.title) || reference,
        images: item?.direct ? artworkImages(item.artwork, "portrait") : [],
        coverage: selections
          .filter((selection) => selection.reference === reference)
          .map(coverage)
          .join(", "),
        item,
      };
    });
  });
}
