import type { ArtworkImage } from "@trakkin/svelte";
import type { BinaryAssetReferenceResponse } from "#/lib/api/generated/client.ts";

export function artworkImages(
  assets: BinaryAssetReferenceResponse[] = [],
  layout: "poster" | "banner" | "icon" = "poster",
): ArtworkImage[] {
  if (layout === "icon")
    return assets.filter(({ kind }) => kind.name === "icon").map(({ href }) => ({ src: href, fit: "contain" }));
  const roles =
    layout === "banner"
      ? ["banner", "backdrop", "background", "landscape", "poster", "cover", "thumbnail", "icon"]
      : ["poster", "cover", "primary", "thumbnail", "thumb", "icon", "background", "backdrop"];
  const rank = (kind: string) => {
    const index = roles.indexOf(kind);
    return index < 0 ? roles.length : index;
  };
  return [...assets]
    .sort((a, b) => rank(a.kind.name) - rank(b.kind.name))
    .map((asset) => ({ src: asset.href, fit: asset.kind.name === "icon" ? "contain" : "cover" }));
}
