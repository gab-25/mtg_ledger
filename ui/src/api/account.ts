// /api/me/, /api/auth/ and /api/account/: who is logged in, login/logout, profile and settings.
import { csrfToken, request } from "./client";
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
    /** Copies in the collection (of the game when `?game=` is sent). */
    copies: number;
    /** Published listings (of the game when `?game=` is sent). */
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
  /** The marketplaces (Cardmarket and CardTrader) and their sync state; the browser extension syncs them. */
  markets: MarketStatus[];
  /** Whether a CardLedger browser extension is paired with the account, and when it last called the API. */
  extension: { paired: boolean; last_seen_at: string | null };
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

/** One security event: sign-in (ok/failed), password change, extension paired/revoked. */
export type ActivityEvent = { at: string; kind: string; text: string; ip: string; device: string };

export type Account = {
  /** The password rules, shown under "New password". */
  password_help: string[];
};

/** Without a game the pending changes count every game. */
export const getMe = (game?: string) => request<Me>("GET", `me/${game ? `?game=${encodeURIComponent(game)}` : ""}`);

/** The login form needs the CSRF cookie before its POST. */
export async function ensureCsrf() {
  if (!csrfToken()) await request<void>("GET", "auth/csrf/");
}

/** `username` takes the username or the email address; without `remember` the session ends with the browser. */
export const login = (username: string, password: string, remember = true) =>
  request<{ ok: true }>("POST", "auth/login/", { username, password, remember });
/** Always answers ok (it never tells whether the email exists). */
export const requestPasswordReset = (email: string) => request<Done>("POST", "auth/password-reset/", { email });
export const confirmPasswordReset = (data: { uid: string; token: string; new_password1: string; new_password2: string }) =>
  request<Done>("POST", "auth/password-reset/confirm/", data);
export const logout = () => request<void>("POST", "auth/logout/");

export const getAccount = () => request<Account>("GET", "account/");
export const updateProfile = (data: { first_name: string; last_name: string; email: string; shop_name?: string }) =>
  request<Done>("PUT", "account/profile/", data);
export const changePassword = (data: { old_password: string; new_password1: string; new_password2: string }) =>
  request<Done>("POST", "account/password/", data);

export const getSettings = () => request<SellerSettings>("GET", "account/settings/");
export const updateSettings = (data: Partial<SellerSettings>) => request<Done>("PUT", "account/settings/", data);
export const getActivity = () => request<{ results: ActivityEvent[] }>("GET", "account/activity/");
