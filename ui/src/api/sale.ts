// /api/listings/: the listings on CardTrader (one per item), the listing form (the sync publishes them).
import type { BadgeData } from "./types";
import type { Done } from "./account";
import { queryString, request } from "./client";

/** A marketplace code. Still read by the repricing, overview and report modules, which drop it in their own tasks. */
export type Market = "cm" | "ct";

/** to_publish: changed here, not on the market yet; error: the market rejected it (see error_message). */
export type ListingStatus = "to_publish" | "published" | "paused" | "error" | "sold";

/** One of the market's closest products the app saw when it found none for certain (`id`: CardTrader blueprint). */
export type IssueCandidate = { name: string; expansion: string; number: string; id: number | null };

/** Why the app could not find the listing's product on its market, or read its offers, at the last sync. */
export type MarketIssue = { text: string; candidates: IssueCandidate[]; at: string | null };

/** The listing's market price, as the app last read it on its market: the lowest comparable offer (same
 * condition, language and foil). All null: never read; market_price null with market_price_at set: no offer there. */
export type ListingMarketPrice = {
  market_price: string | null;
  market_offers: number | null;
  market_price_at: string | null;
  /** Null: none (absent from older servers). */
  market_issue?: MarketIssue | null;
};

/** One listing: an item on sale. */
export type SaleRow = ListingMarketPrice & {
  item_id: number;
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
  /** Filters ignored. */
  stats: ListingStats;
  status: string;
  /** Whether `?below_market=1` (the Underpriced tab) is applied. */
  below_market: boolean;
  results: SaleRow[];
};

/** price "": no price, the next sync prices it from the market (refused for a listing already on its market). */
export type ListingFields = { quantity: string; price: string; status: string };

/** The card's CardTrader product: `product_id` (blueprint) and `url` to open it there, null when not known;
 * `source`: where the id comes from ("catalog", or "learned" by the sync). */
export type MarketLink = { product_id: number | null; source: "catalog" | "learned" | null; url: string | null };

/** The listing of an item (GET answers 404 for an item that is not for sale). */
export type Listing = ListingMarketPrice & {
  quantity: number;
  /** Null: not priced yet, the next sync prices it from the market. */
  price: string | null;
  status: ListingStatus;
  error_message: string;
  listed_at: string | null;
  /** Its id on the market, "" before it is published there. */
  market_listing_id: string;
  market_link: MarketLink;
};

export type BulkListingAction = "pause" | "resume" | "delete";
/** ids are collection item ids. */
export type BulkListingFields = { ids: number[]; action: BulkListingAction };

/** `params`: the listings' query (`status`, `ordering`, `q` and the column filters; lists are `a,b`). */
export const getListings = (params: URLSearchParams) =>
  request<Listings>("GET", `listings/${queryString(params)}`);
export const getListing = (itemPk: number) => request<Listing>("GET", `listings/${itemPk}/`);
export const saveListing = (itemPk: number, data: ListingFields) => request<Done>("PUT", `listings/${itemPk}/`, data);
export const deleteListing = (itemPk: number) => request<Done>("DELETE", `listings/${itemPk}/`);
export const bulkListings = (data: BulkListingFields) => request<Done & { count?: number }>("POST", "listings/bulk/", data);
