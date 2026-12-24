// /api/repricing/: rules that set listing prices in CardLedger (the next extension Sync pushes them to the markets).
import type { Market } from "../components/MarketBadge";
import type { Done } from "./account";
import { request } from "./client";

export type RuleKind = "price" | "floor" | "over_time";
export type RuleMarkets = "all" | Market;
export type Reference = "market" | "cost" | "other_market" | "current";
export type ConditionField =
  | "game" | "rarity" | "condition" | "language" | "foil" | "is_product" | "set" | "market" | "listed_days"
  | "both_markets" | "cost_known";
export type ConditionOp = "in" | "eq" | "gte" | "lte" | "between";
/** `value`: a list for "in", a boolean for "eq", a number (string) for gte/lte, [min, max] for "between". */
export type RuleCondition = { field: ConditionField; op: ConditionOp; value: string[] | boolean | string | [string, string] };

export type RuleFields = {
  name: string;
  kind: RuleKind;
  markets: RuleMarkets;
  conditions: RuleCondition[];
  reference: Reference;
  adjust_pct: string;
  adjust_abs: string;
  /** "" = the seller's price rounding setting. */
  round_to: "" | "0.01" | "0.05" | "0.10" | "0.50" | "1.00";
  /** Over-time rules: one step of adjust_pct every this many days. */
  interval_days: number | null;
  enabled: boolean;
  draft: boolean;
  position?: number;
};

export type Rule = RuleFields & {
  id: number;
  position: number;
  created_at: string;
  updated_at: string;
  stats: { matched: number; last_moved: number | null; last_blocked: number | null };
};

export type PriceChange = {
  listing_id: number; item_id: number; name: string; set_code: string; condition: string; language: string;
  foil: boolean; market: Market; from: string; to: string; rule: string | null; floor_rule: string | null;
  blocked_by_floor: boolean;
};

export type RepricingPreview = {
  totals: {
    changes: number; raised: number; lowered: number; value_delta: string; blocked: number;
    by_market: Record<Market, number>;
  };
  biggest: Pick<PriceChange, "listing_id" | "name" | "set_code" | "condition" | "foil" | "market" | "from" | "to">[];
  results: PriceChange[];
  count: number;
  page: number;
  num_pages: number;
};

export type Run = {
  id: number; started_at: string; finished_at: string | null; trigger: "manual" | "sync" | "adhoc"; dry_run: boolean;
  changes: number; raised: number; lowered: number; value_delta: string; blocked: number;
};
export type RunDetail = Run & { results: PriceChange[]; count: number; page: number; num_pages: number };

export type Quote = { markets: { market: Market; price: string | null; rule: string | null; floor_rule: string | null; note: string }[] };

export type AdhocMode = "market_pct" | "change" | "set";
export type AdhocFields = {
  ids: number[];
  mode: AdhocMode;
  value: string;
  /** For mode "change". */
  unit?: "pct" | "eur";
  basis: "market" | "current" | "cost";
  markets: Market[];
  dry_run: boolean;
};
export type AdhocPreview = {
  results: { item_id: number; name: string; now: Record<Market, string | null>; new: Record<Market, string | null>; note: string }[];
};

export const getRules = () => request<{ results: Rule[] }>("GET", "repricing/rules/");
export const createRule = (data: RuleFields) => request<Done & { id: number }>("POST", "repricing/rules/", data);
export const updateRule = (id: number, data: Partial<RuleFields>) => request<Done>("PATCH", `repricing/rules/${id}/`, data);
export const deleteRule = (id: number) => request<Done>("DELETE", `repricing/rules/${id}/`);
export const reorderRules = (ids: number[]) => request<Done>("POST", "repricing/rules/reorder/", { ids });
export const previewRule = (data: RuleFields & { id?: number }) =>
  request<{ matched: number; moves: number; up: number; down: number }>("POST", "repricing/rules/preview/", data);
/** The preview of a run now: the changes filtered, ordered and paged by `params` (`market`, column params, `page`). */
export function getPreview(params = new URLSearchParams()) {
  const query = params.toString();
  return request<RepricingPreview>("GET", `repricing/preview/${query ? `?${query}` : ""}`);
}
export const runRepricing = () =>
  request<Done & { run_id: number; changes: number; raised: number; lowered: number }>("POST", "repricing/run/");
/** The runs, filtered and ordered by the history's column params. */
export function getRuns(params = new URLSearchParams()) {
  const query = params.toString();
  return request<{ results: Run[] }>("GET", `repricing/runs/${query ? `?${query}` : ""}`);
}
/** A run with its changes filtered, ordered and paged by `params` (column params, `page`). */
export function getRun(id: number, params = new URLSearchParams()) {
  const query = params.toString();
  return request<RunDetail>("GET", `repricing/runs/${id}/${query ? `?${query}` : ""}`);
}
export function getQuote(q: { printing: string; condition?: string; language?: string; foil?: boolean; cost?: string }) {
  const params = new URLSearchParams({ printing: q.printing });
  if (q.condition) params.set("condition", q.condition);
  if (q.language) params.set("language", q.language);
  if (q.foil) params.set("foil", "1");
  if (q.cost) params.set("cost", q.cost);
  return request<Quote>("GET", `repricing/quote/?${params}`);
}
export function adhocReprice(data: AdhocFields & { dry_run: true }): Promise<AdhocPreview>;
export function adhocReprice(data: AdhocFields & { dry_run: false }): Promise<Done & { count: number }>;
export function adhocReprice(data: AdhocFields) {
  return request<AdhocPreview | (Done & { count: number })>("POST", "repricing/adhoc/", data);
}
