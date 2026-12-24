// The CardLedger extension API contract (/api/extension/*), see cardledger_core's extension endpoints.
// Ledger codes: condition M|NM|EX|GD|LP|PL|PO, language EN|IT|DE|FR|ES|PT|JP|KO|ZHS|RU.

import type { LookupCount } from "./lookups";

export type MarketCode = "cm" | "ct";
export const MARKETS: readonly MarketCode[] = ["cm", "ct"];
export const MARKET_NAMES: Record<MarketCode, string> = { cm: "Cardmarket", ct: "CardTrader" };

export interface User {
  username: string;
  full_name: string;
}

export interface ClaimResponse {
  token: string;
  user: User;
}

export interface MarketStatus {
  code: MarketCode;
  name: string;
  connected: boolean;
  status: "ok" | "error" | "never" | "off" | string;
  last_sync: string | null;
  handle: string;
}

export interface StatusResponse {
  user: User;
  markets: MarketStatus[];
  pending: Partial<Record<MarketCode, number>>;
  /** Create/update changes left out of the plan while they wait for a price. Absent from older servers. */
  unpriced?: Partial<Record<MarketCode, number>>;
}

export interface PlanItem {
  id: number;
  /** The catalog printing id, `<game>:<set code>:<number>[:<variant>]`. */
  printing_id: string;
  name: string;
  /** The catalog's own (lower-case) set code. */
  set_code: string;
  set_name: string;
  /** The Cardmarket expansion name learned for this printing's set, if any. */
  cm_expansion_name: string | null;
  collector_number: string;
  variant: string;
  rarity: string;
  kind: "card" | "sealed";
  game: string;
  cm_product_id: number | null;
  ct_blueprint_id: number | null;
  condition: string;
  language: string;
  foil: boolean;
}

export type PlanAction = "create" | "update" | "delete";

export interface PlanChange {
  listing_id: number;
  action: PlanAction;
  market_listing_id: string;
  item: PlanItem;
  quantity: number;
  price: string | number;
  comment: string;
}

export interface Plan {
  market: MarketCode;
  /**
   * Slugs of the games the user has listings of on the market (any status): their stock and orders are read on every
   * sync, also with nothing to push (Cardmarket's seller pages and CardTrader's "My items" are per game). Absent
   * from older servers.
   */
  games?: string[];
  changes: PlanChange[];
  /** Listing ids left out of `changes` because they have no price yet. Absent from older servers. */
  unpriced?: number[];
  /**
   * Cardmarket: ids of the shipped orders whose commission CardLedger does not know yet (the order page shows none);
   * the extension reads it from the transactions page and reports it in `fees`. Absent from older servers.
   */
  fees_wanted?: string[];
}

/** The commission the market took on one order, in euros ("0.23"). */
export interface FeeRow {
  market_order_id: string;
  market_fee: string;
}

/** A listing whose price the extension must read on its market (prices phase). */
export interface PriceItem {
  listing_id: number;
  condition: string;
  language: string;
  foil: boolean;
  item: PlanItem;
}

export interface PricesNeeded {
  market: MarketCode;
  items: PriceItem[];
}

/**
 * One of the market's closest products shown to the seller when the lookup found none for certain (`id`: Cardmarket
 * product / CardTrader blueprint).
 */
export interface Candidate {
  name: string;
  expansion: string;
  number: string;
  id: number | null;
}

/** A listing CardLedger asked about that got no price row: why (product not found, offers unreadable, ...). */
export interface PriceIssue {
  listing_id: number;
  reason: string;
  candidates?: Candidate[];
}

/** `price` is the lowest comparable offer (decimal string), null when there is none. */
export interface PriceRow {
  listing_id: number;
  price: string | null;
  offers: number;
  cm_product_id?: number;
  ct_blueprint_id?: number;
}

export interface PricesResult {
  saved: number;
  skipped: number;
  repriced: number;
  /** Issues kept by the server. Absent from older servers. */
  unresolved?: number;
}

export interface ChangeResult {
  listing_id: number;
  ok: boolean;
  market_listing_id?: string;
  /** CardTrader: the blueprint the market chose for the listing, when CardLedger didn't know it. */
  ct_blueprint_id?: number | null;
  /** Cardmarket: the product the listing was matched to, when CardLedger didn't know it. */
  cm_product_id?: number | null;
  /** Cardmarket: the expansion name the market showed for the listing's set. */
  cm_expansion_name?: string;
  error?: string;
  /** A failed lookup: the market's closest products, kept by CardLedger on the listing for the seller. */
  candidates?: Candidate[];
}

export interface StockRow {
  market_listing_id: string;
  cm_product_id?: number | null;
  ct_blueprint_id?: number | null;
  name: string;
  set_code: string;
  collector_number: string;
  condition: string;
  language: string;
  foil: boolean;
  quantity: number;
  price: string;
}

export type OrderState = "paid" | "sent" | "arrived" | "canceled";

export interface OrderItemRow {
  market_item_id: string;
  market_listing_id?: string;
  name: string;
  expansion: string;
  condition: string;
  language: string;
  foil: boolean;
  quantity: number;
  price: string | null;
}

export interface OrderRow {
  market_order_id: string;
  state: OrderState;
  buyer_username: string;
  buyer_name: string;
  ship_name: string;
  ship_street: string;
  ship_zip: string;
  ship_city: string;
  ship_province: string;
  ship_country: string;
  ship_country_code: string;
  ship_note: string;
  shipping_method: string;
  tracked: boolean;
  tracking_code: string;
  paid_at: string | null;
  sent_at: string | null;
  items_total: string | null;
  shipping_cost: string | null;
  market_fee: string | null;
  total: string | null;
  net: string | null;
  currency: string;
  items: OrderItemRow[];
}

export interface Report {
  run_id: string;
  market: MarketCode;
  started_at: string;
  finished_at: string;
  results: ChangeResult[];
  stock?: StockRow[];
  orders?: OrderRow[];
  fees?: FeeRow[];
  error?: string;
}

export interface ReportResponse {
  applied: number;
  conflicts: number;
  orders_new: number;
  unmatched: unknown[];
}

export interface ShippedRequest {
  market: MarketCode;
  market_order_id: string;
  tracking_code: string;
}

/** What one adapter run gathers; the orchestrator turns it into the Report. */
export interface MarketRunOutput {
  results: ChangeResult[];
  stock?: StockRow[];
  orders?: OrderRow[];
  /** Commissions read for the plan's `fees_wanted` (Cardmarket). */
  fees?: FeeRow[];
  /** Seller name on the market, when the adapter learns it (shown in the popup). */
  handle?: string;
  /** How the plan's creates got their market id (not reported: shown in the popup and logged). */
  lookups?: LookupCount;
}
