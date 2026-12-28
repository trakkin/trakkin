import type { CatalogViewMode } from "#/routes/catalog/preferences.ts";

export const maxCatalogLimit = 100;

export type CatalogLayout = {
  limit: number;
  columns: number;
  gap: number;
  rowHeight: number;
};

export function catalogLayout(
  width: number,
  height: number,
  rem: number,
  view: CatalogViewMode,
  flattened: boolean,
): CatalogLayout {
  const wide = width >= 36 * rem;
  if (view === "list") {
    const minRow = (flattened && !wide ? 4.25 : 3.25) * rem;
    const available = height - (wide ? 2 * rem : 0) - 2;
    const limit = Math.max(1, Math.min(maxCatalogLimit, Math.floor(available / minRow)));
    const rowHeight = Math.max(minRow, Math.min(minRow + 8, Math.floor(available / limit)));
    return { limit, columns: 1, gap: 0, rowHeight };
  }

  const gap = (wide ? 1 : 0.75) * rem;
  const caption = flattened ? 1.25 * rem : 0;
  const targetWidth = (wide ? 9.5 : 8.5) * rem;
  const posterRatio = 3 / 2;
  const maxRows = Math.round(Math.sqrt((maxCatalogLimit * (height + gap)) / ((width + gap) * posterRatio)));
  const idealRows = (height + gap) / (targetWidth * posterRatio + caption + gap);
  const minRows = height >= 2 * (8 * rem + caption) + gap ? 2 : 1;
  const rows = Math.max(minRows, Math.min(Math.round(idealRows), maxRows, maxCatalogLimit));
  const rowHeight = Math.max(5 * rem + caption, Math.floor((height + gap) / rows - gap));
  const posterWidth = (rowHeight - caption) / posterRatio;
  const minWidth = (wide ? 7.5 : 6) * rem;
  const columns = Math.max(
    1,
    Math.min(
      Math.max(2, Math.round((width + gap) / (posterWidth + gap))),
      Math.floor((width + gap) / (minWidth + gap)),
      Math.floor(maxCatalogLimit / rows),
    ),
  );
  return { limit: columns * rows, columns, gap, rowHeight };
}
