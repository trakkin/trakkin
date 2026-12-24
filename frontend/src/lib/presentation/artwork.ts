import type { ArtworkImage } from "@trakkin/svelte";
import type { Artwork } from "#/lib/api/generated/client.ts";

type Shape = keyof Artwork;

const preferences: Record<Shape, readonly { shape: Shape; fit: ArtworkImage["fit"] }[]> = {
  portrait: [
    { shape: "portrait", fit: "cover" },
    { shape: "square", fit: "contain" },
    { shape: "landscape", fit: "cover" },
  ],
  landscape: [
    { shape: "landscape", fit: "cover" },
    { shape: "portrait", fit: "cover" },
    { shape: "square", fit: "contain" },
  ],
  square: [
    { shape: "square", fit: "cover" },
    { shape: "portrait", fit: "contain" },
    { shape: "landscape", fit: "cover" },
  ],
};

export function artworkImages(artwork: Artwork, slot: Shape): ArtworkImage[] {
  return preferences[slot].flatMap(({ shape, fit }) => {
    const src = artwork[shape];
    return src ? [{ src, fit }] : [];
  });
}

export function iconImages(...icons: (string | null)[]): ArtworkImage[] {
  return icons.flatMap((src) => (src ? [{ src, fit: "cover" }] : []));
}
