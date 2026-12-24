// /api/reports/: sales, profit and costs over a date range (orders counted by payment date, canceled/merged left out).
import { request } from "./client";
import type { Market } from "./sale";

export type ReportParams = {
  /** "YYYY-MM-DD"; both omitted = the last 30 days. */
  from?: string;
  to?: string;
  /** The game's slug: a report is always of one game. */
  game: string;
  /** "" (or omitted) for every market. */
  market?: Market | "";
};

export type Report = {
  range: { from: string; to: string; prev_from: string; prev_to: string };
  kpis: {
    net_sales: string;
    /** The same length of time just before `from`. */
    net_sales_prev: string;
    /** Net of the lines with a known cost, minus that cost; null when no line has one. */
    gross_profit: string | null;
    /** Share of the net sales whose cost is known (e.g. "82.5"). */
    profit_coverage_pct: string | null;
    orders: number;
    avg_basket: string | null;
    fees: string;
    postage: string;
    /** Σ cost × quantity of the lines whose item has a cost. */
    cost_of_goods: string;
    /** Net sales − postage − cost_of_goods (a line without a cost counts none). */
    net_profit: string;
  };
  /** Monday-start weeks of the range, oldest first. */
  weeks: { week_start: string; net_sales: string; profit: string | null }[];
  by_market: { market: Market; share_pct: string; net_sales: string; orders: number; fees: string; margin_pct: string | null }[];
  /** The top 50 sets by net sales. */
  by_set: {
    name: string; code: string; game: string; units: number; net_sales: string; profit: string | null;
    margin_pct: string | null; days_to_sell: number | null;
  }[];
  /** ISO 3166 alpha-2 codes ("" when unknown). */
  by_country: { code: string; orders: number; share_pct: string }[];
};

function reportQuery({ from, to, game, market }: ReportParams): string {
  const query = new URLSearchParams();
  if (from) query.set("from", from);
  if (to) query.set("to", to);
  query.set("game", game);
  if (market) query.set("market", market);
  return `?${query}`;
}

/** `table`: the "Profit by set" table's own params (`ordering`, column filters), beside the page's period and market. */
export function getReport(params: ReportParams, table?: URLSearchParams) {
  const query = new URLSearchParams(reportQuery(params));
  table?.forEach((value, key) => query.set(key, value));
  return request<Report>("GET", `reports/?${query}`);
}

/** Every set of the report as CSV (a plain download link). */
export const setsCsvUrl = (params: ReportParams) => `/api/reports/sets.csv${reportQuery(params)}`;
