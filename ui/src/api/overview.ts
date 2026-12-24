// /api/overview/: the dashboard of one game (never all of them). An order counts for the game when one of its lines is
// of it, for the share of its value in those lines (as in the reports).
import { gameQuery, request } from "./client";
import type { Market } from "./sale";

/** The period of the sales figures: the last 7 or 30 days, the quarter or the year to date. */
export type Period = "7d" | "30d" | "qtd" | "ytd";

/** A "Needs attention" row built by the server; `href` is an SPA path. */
export type OverviewAlert = {
  kind: string;
  title: string;
  sub: string;
  href: string;
  tone: "warn" | "danger" | "off" | "ok" | "info" | "bad" | string;
};

export type Overview = {
  /** 12 Monday-start weeks, oldest first, the current one last; zeros included. */
  revenue_weeks: { week_start: string; total: string; singles?: string; sealed?: string }[];
  revenue_30d: string | null;
  revenue_prev_30d: string | null;
  orders_30d: number;
  avg_basket_30d: string | null;
  /** As in the reports: the orders' net shared over the game's lines minus their cost (none = €0); null without sales. */
  gross_profit_30d: string | null;
  /** The figures of the period (the `_30d` fields above are kept for compatibility); absent from an older backend. */
  period?: Period;
  revenue?: string | null;
  /** Revenue of the previous period of the same length. */
  revenue_prev?: string | null;
  orders?: number;
  avg_basket?: string | null;
  gross_profit?: string | null;
  /** The orders' net (after market fees) shared over the game's lines; null without sales. */
  net_sales?: string | null;
  /** gross_profit / net_sales × 100, "52.0"; null without sales. */
  gross_margin_pct?: string | null;
  /** Copies sold in the period / (copies in stock at its start + copies added in it) × 100, "14.2"; null when none. */
  sell_through?: string | null;
  sell_through_prev?: string | null;
  /** What needs attention, built by the server. */
  alerts?: OverviewAlert[];
  /** The game's 5 sets with the largest value on sale (copies on sale × the lowest active listing price), largest first. */
  stock_by_set: { code: string; name: string; value: string }[];
};

/**
 * The dashboard of `game`, the sales of `period` (default 30d) on `market` ("" every market).
 * Only the params given are sent.
 */
export function getOverview(game: string, options: { period?: Period | ""; market?: Market | "" } = {}) {
  const params = new URLSearchParams();
  if (options.period) params.set("period", options.period);
  if (options.market) params.set("market", options.market);
  return request<Overview>("GET", `overview/${gameQuery(game, params)}`);
}
