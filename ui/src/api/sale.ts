// /api/listings/: the listings on Cardmarket and CardTrader (one per item and market), the listing form (the extension publishes them).
import type { BadgeData } from "./types";
import type { Done } from "./account";
import { gameQuery, request } from "./client";

/** A marketplace: "cm" Cardmarket, "ct" CardTrader. */
export type Market = "cm" | "ct";

/** to_publish: changed here, not on the market yet; error: the market rejected it (see error_message). */
export type ListingStatus = "to_publish" | "published" | "paused" | "error" | "sold";

/** One of the market's closest products the extension saw when it found none for certain (`id`: Cardmarket product,
 * CardTrader blueprint). */
export type IssueCandidate = { name: string; expansion: string; number: string; id: number | null };

/** Why the extension could not find the listing's product on its market, or read its offers, at the last sync. */
export type MarketIssue = { text: string; candidates: IssueCandidate[]; at: string | null };

/** The listing's market price, as the extension last read it on its market: the lowest comparable offer (same
 * condition, language and foil). All null: never read; market_price null with market_price_at set: no offer there. */
export type ListingMarketPrice = {
  market_price: string | null;
  market_offers: number | null;
  market_price_at: string | null;
  /** Null: none (absent from older servers). */
  market_issue?: MarketIssue | null;
};

/** One listing: an item on one market. */
export type SaleRow = ListingMarketPrice & {
  item_id: number;
  market: Market;
  name: string;
  set_code: string;
  condition: string;
  language: string;
  foil: boolean;
  quantity: number;
  /** Null: not priced yet, the next sync prices it from the market. */
  price: string | null;
  status: ListingStatus;
  /** Why the market rejected it ("" unless status is error). */
  error_message: string;
  /** When it was first published, null before. */
  listed_at: string | null;
  badge: BadgeData;
  /** (price − market price) / market price × 100, one decimal ("-10.0"); null without either. */
  vs_market: string | null;
};

export type ListingStats = {
  active: number; value: string; sold_month: number; to_publish: number; paused: number; error: number;
  /** The active listings priced under their market price (the Underpriced tab). */
  below_market: number;
};

export type Listings = {
  /** Every market (filters ignored). */
  stats: ListingStats;
  /** The same stats per market. */
  by_market: Record<Market, ListingStats>;
  status: string;
  /** Whether `?below_market=1` (the Underpriced tab) is applied. */
  below_market: boolean;
  /** The market filter applied, "" for all. */
  market: Market | "";
  results: SaleRow[];
};

/** price "": no price, the next sync prices it from the market (refused for a listing already on its market). */
export type ListingFields = { market: Market; quantity: string; price: string; status: string };

/** The seller's own link of the item's card to a product on the market: `product_id` (Cardmarket product, CardTrader
 * blueprint) and `url` to open it there, null when not known; `pending_url`: a pasted Cardmarket URL the extension
 * reads at the next sync (Cardmarket URLs carry no id). */
export type MarketLink = { product_id: number | null; pending_url: string | null; url: string | null };

/** The listing of an item on one market. */
export type MarketListing = ListingMarketPrice & {
  market: Market;
  quantity: number;
  /** Null: not priced yet, the next sync prices it from the market. */
  price: string | null;
  status: ListingStatus;
  error_message: string;
  listed_at: string | null;
  /** Its id on the market, "" before it is published there. */
  market_listing_id: string;
  /** Absent from older servers. */
  market_link?: MarketLink;
};

export type ListingDetail = {
  game: string;
  item: { id: number; name: string; set_code: string; condition: string; language: string; foil: boolean; quantity: number };
  /** The markets the item is listed on (none when not for sale). */
  listings: MarketListing[];
};

export type BulkListingAction = "pause" | "resume" | "delete";
/** ids are collection item ids; with a market only that market's listings, without every market's. */
export type BulkListingFields = { ids: number[]; market?: Market; action: BulkListingAction };

/** `params`: the listings' query (`status`, `market`, `ordering`, `q` and the column filters; lists are `a,b`). */
export const getListings = (game: string, params: URLSearchParams) =>
  request<Listings>("GET", `listings/${gameQuery(game, params)}`);
export const getListing = (itemPk: number) => request<ListingDetail>("GET", `listings/${itemPk}/`);
export const saveListing = (itemPk: number, data: ListingFields) => request<Done>("PUT", `listings/${itemPk}/`, data);
export const deleteListing = (itemPk: number, market: Market) =>
  request<Done>("DELETE", `listings/${itemPk}/?market=${market}`);
/** Links the item's card to the product of `url` on `market` ("" clears the link). 409 `blocked` while a listing of
 * the card is still on that market; 400 on `url` for a URL that is not that market's product of the card's game. */
export const setMarketLink = (itemPk: number, market: Market, url: string) =>
  request<{ market_link: MarketLink }>("PUT", `listings/${itemPk}/market-link/`, { market, url });
export const bulkListings = (data: BulkListingFields) => request<Done & { count?: number }>("POST", "listings/bulk/", data);
