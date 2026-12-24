// /api/catalog/: every printing of the game's catalog, cards and sealed, with the user's copies (the catalog holds no
// prices: market prices are read per listing from the market windows).
import type { Page } from "./collection";
import { gameQuery, request } from "./client";
import type { PrintingKind } from "./types";

/** What every row naming a printing carries (catalog, collection rows, items). */
export type PrintingFields = {
  kind: PrintingKind;
  name: string;
  expansion_code: string;
  expansion_name: string;
  number: string;
  variant: string;
  rarity: string;
  finishes: string[];
  /** The source's category ("" when it has none). */
  category: string;
  /** The catalog image, thumbnail and large version ("" when the printing has none). */
  image_url: string;
  image_large_url: string;
  /** False when the printing is no longer in the catalog (a collection row kept after a catalog change). */
  in_catalog: boolean;
};

export type Printing = PrintingFields & {
  id: string;
  owned_qty: number | null;
  /** Release year of the expansion, null when unknown. */
  year: number | null;
  /** Copies the user sold in the last 30 days, null when not logged in to a collection. */
  sold_30d: number | null;
  /** Locations holding the user's copies of this printing. */
  owned_locations: string[];
};

export type CatalogFilters = {
  q: string; set: string; number: string; kind: string; category: string; owned: boolean;
  /** Exact rarity ("" = any) and ordering "name" | "year" | "" (default: relevance, or the latest releases). */
  rarity: string; ordering: string;
};

/** A page of products. */
export type CatalogPage = Page<Printing> & {
  /** The rarities present in the game, for the filter. */
  rarities?: string[];
  /** With no results: a close product name to suggest ("Did you mean"), null when none. */
  suggestion?: string | null;
};

/**
 * A search (`searched: true`), or, with no filters, the latest releases: products of the newest sets first
 * (gab-25/cardledger_core#30). A backend without that sends only `searched` and `filters`.
 */
export type CatalogSearch =
  | ({ searched: false; filters: CatalogFilters } & (CatalogPage | { results?: undefined }))
  | (CatalogPage & { searched: true; filters: CatalogFilters });

export const searchCatalog = (game: string, params: URLSearchParams) =>
  request<CatalogSearch>("GET", `catalog/${gameQuery(game, params)}`);
export const getCategories = (game: string) => request<string[]>("GET", `catalog/categories/${gameQuery(game)}`);

