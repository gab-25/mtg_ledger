// /api/me/ and /api/account/: who is using the app, profile and settings.
import { request } from "./client";
import type { Msg } from "./types";

export type Done = { messages: Msg[] };

export type Me = {
  user: {
    username: string;
    first_name: string;
    last_name: string;
    full_name: string;
    email: string;
    is_staff: boolean;
    date_joined: string;
    last_login: string | null;
    shop_name: string;
  };
  counts: {
    /** Listings to publish with a price: what the next sync pushes. */
    pending_changes: number;
    /** Listings to publish still waiting for a price, left out of the sync (absent from older servers). */
    unpriced?: number;
    orders_to_ship: number;
    /** Copies in the collection. */
    copies: number;
    /** Published listings. */
    live_listings: number;
    /** Orders to pack or being picked, every market. */
    orders_to_pack: number;
    /** Late shipments and untracked ones past their expected date. */
    shipment_problems: number;
    /** Enabled repricing rules (drafts excluded) and all rules. */
    rules_on: number;
    rules_total: number;
    /** Purchase lots in the post, received or grading. */
    lots_to_process: number;
  };
  /** The marketplaces (Cardmarket and CardTrader) and their sync state; the Sync page syncs them. */
  markets: MarketStatus[];
};

export type MarketStatus = {
  code: "cm" | "ct";
  name: string;
  connected: boolean;
  /** ok: last sync fine; error: last sync failed; never: connected but never synced; off: not connected. */
  status: "ok" | "error" | "never" | "off";
  last_sync: string | null;
  /** The seller name on the market ("" or missing when unknown). */
  handle?: string;
};

/** How CardLedger sells for the user. */
export type SellerSettings = {
  auto_import_orders: boolean;
  push_prices: boolean;
  hold_below_cost: boolean;
  default_condition: string;
  /** Round bulk prices to this step: "0.05" | "0.10" | "0.50" | "1.00"; "" = the default step (0.05). */
  price_rounding: string;
};

export const getMe = () => request<Me>("GET", "me/");

export const updateProfile = (data: { first_name?: string; last_name?: string; email?: string; shop_name?: string }) =>
  request<Done>("PUT", "account/profile/", data);

export const getSettings = () => request<SellerSettings>("GET", "account/settings/");
export const updateSettings = (data: Partial<SellerSettings>) => request<Done>("PUT", "account/settings/", data);

/** The CardTrader API token is write-only: the server says whether it is set and the seller it belongs to, never the token. */
export type CardTraderToken = { set: boolean; handle: string };

export const getCardTraderToken = () => request<CardTraderToken>("GET", "account/cardtrader/");
export const setCardTraderToken = (token: string) => request<CardTraderToken>("PUT", "account/cardtrader/", { token });
export const clearCardTraderToken = () => request<void>("DELETE", "account/cardtrader/");
