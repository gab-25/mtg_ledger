// /api/collection/ and /api/choices/: the collection, its cards, CSV import/export.
import type { MarketReading } from "../components/MarketPrices";
import type { BadgeData } from "./types";
import type { Done } from "./account";
import type { PrintingFields } from "./catalog";
import { gameQuery, request } from "./client";
import type { ListingStatus, Market } from "./sale";

export type Choice = [string, string];
export type Choices = { conditions: Choice[]; languages: Choice[]; listing_statuses: Choice[] };

export type Page<T> = { results: T[]; count: number; page: number; num_pages: number };

export type CollectionRow = PrintingFields & {
  id: number;
  /** The id of the printing the copies are of (`<game>:<set>:<number>[:<variant>]`). */
  printing: string;
  set_code: string;
  foil: boolean;
  condition: string;
  condition_label: string;
  language: string;
  quantity: number;
  /** The item's market price: the lowest of its active listings' (read from the market windows), null without one. */
  market_price: string | null;
  /** The market price read for each active listing of the item, at least once (price null: no offer there). */
  market: MarketReading[];
  badge: BadgeData;
  /** Purchase price per copy, null when not entered. */
  cost: string | null;
  /** Storage location ("" when unset), e.g. "A3·12". */
  location: string;
  /** The lowest price of the item's active listings (any market), null with none. */
  listing_price: string | null;
  /** The worst gap (%, one decimal, "-10.0") of an active listing's price from its own market price; null with none. */
  vs_market: string | null;
  /** The margin (%, rounded, "50") of `listing_price` on the cost; null without either. */
  margin: string | null;
  /** The item's listings, one per market it is listed on. */
  listings: { market: Market; status: ListingStatus; price: string | null }[];
  /** The code of the purchase lot the copies came from ("PL-0412"), null when none. */
  lot: string | null;
  added_at: string;
};

/** The views of the inventory (`?view=`, the page shows all but below_market, which is the Listings' Underpriced tab):
 * below_market = an active listing priced under its market price, stale =
 * added over 90 days ago, bulk = market price under €0.50. */
export type InventoryView = "all" | "below_market" | "not_listed" | "stale" | "bulk";

export type Collection = Page<CollectionRow> & {
  /** Whole game, filters ignored. */
  stats: {
    total: number | null; unique: number; for_sale: number;
    cost_value: string | null; below_market: number; not_listed: number; stale: number;
    /** Per item: the largest active listing quantity × the lowest active listing price; '0.00' when nothing priced is on sale. */
    value_on_sale: string | null;
  };
  /** Rows per view with the other filters applied (not `view` itself). */
  views: Record<InventoryView, number>;
  /** The view applied (an unknown one falls back to "all"). */
  view: InventoryView;
  sets: string[];
  /** The categories present in the collection, for the filter. */
  categories: string[];
  filtered: boolean;
};

/** The fields of the edit form (ItemForm): the copies only, the product never changes. */
export type ItemFields = {
  condition: string;
  language: string;
  foil: boolean;
  quantity: string;
  /** Purchase price per copy; "" clears it. Left out: unchanged. */
  cost?: string;
  location?: string;
  /** The purchase lot's code ("PL-0412"); "" clears it. Left out: unchanged. */
  lot?: string;
};

/** The body of an addition from the catalog (CatalogItemForm): condition and foil for cards only; the language is always
 * sent. */
export type CatalogItemFields = {
  printing: string;
  cost?: string;
  location?: string;
  /** The purchase lot's code ("PL-0412"). */
  lot?: string;
  /** Create listings (to publish) on these markets at the price the repricing rules quote. */
  list_on?: ("cm" | "ct")[];
  condition?: string;
  language?: string;
  foil?: boolean;
  quantity: string;
};

export type Item = Omit<ItemFields, "quantity" | "cost" | "location" | "lot"> & PrintingFields & {
  id: number;
  printing: string;
  set_code: string;
  quantity: number;
  /** As on the collection rows. */
  market_price: string | null;
  market: MarketReading[];
  has_listing: boolean;
  game: string;
  cost: string | null;
  location: string;
  lot: string | null;
};

/** Bulk change of the user's items in a game; list puts them on sale at the price the repricing rules quote, or
 * unpriced (priced at the next sync from the market). */
export type BulkFields = {
  action: "set_location" | "delete" | "list"; ids: number[]; location?: string;
  /** list: the markets to list on (the server's default is ["ct"]). */
  markets?: Market[];
};

export const exportUrl = (game: string) => `/api/collection/export/${gameQuery(game)}`;

export const getChoices = () => request<Choices>("GET", "choices/");
export const getCollection = (game: string, params: URLSearchParams) =>
  request<Collection>("GET", `collection/${gameQuery(game, params)}`);
export const getItem = (pk: number) => request<Item>("GET", `collection/${pk}/`);
export const addToCollection = (data: CatalogItemFields) =>
  request<Done & { id: number }>("POST", "collection/", data);
export const updateItem = (pk: number, data: ItemFields) => request<Done>("PUT", `collection/${pk}/`, data);
export const deleteItem = (pk: number) => request<Done>("DELETE", `collection/${pk}/`);
export const bulkUpdate = (game: string, data: BulkFields) =>
  request<Done & { count: number }>("POST", `collection/bulk/${gameQuery(game)}`, data);
export const getImportColumns = () => request<{ columns: string[] }>("GET", "collection/import/");
export function importCsv(game: string, file: File | null) {
  const form = new FormData();
  if (file) form.append("file", file);
  return request<Done>("POST", `collection/import/${gameQuery(game)}`, form);
}

/** A view of the inventory saved by the user: a name for a query string (filters, view, search; never the page). */
export type SavedView = { id: number; name: string; query: string; position: number };

export const getViews = (game: string) => request<{ results: SavedView[] }>("GET", `collection/views/${gameQuery(game)}`);
export const createView = (game: string, data: { name: string; query: string }) =>
  request<SavedView>("POST", `collection/views/${gameQuery(game)}`, data);
export const updateView = (pk: number, data: Partial<Pick<SavedView, "name" | "query" | "position">>) =>
  request<SavedView>("PATCH", `collection/views/${pk}/`, data);
export const deleteView = (pk: number) => request<Done>("DELETE", `collection/views/${pk}/`);
