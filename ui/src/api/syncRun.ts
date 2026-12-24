// /api/sync/run/: the sync of a market (Cardmarket, CardTrader) as a backend job, one per market.
import { ApiError, request } from "./client";

export type SyncMarket = "cm" | "ct";
export type SyncState = "idle" | "running" | "done" | "failed";
export type SyncPhase = "prices" | "plan" | "apply" | "report";

export type RunSummary = {
  run_id: string;
  market: SyncMarket;
  started_at: string;
  finished_at: string;
  /** The run completed and its report was applied. */
  ok: boolean;
  /** What went wrong on the market, if anything. */
  error?: string;
  /** The report could not be applied. */
  reportError?: string;
  handle?: string;
  changes: number;
  published: number;
  failed: number;
  stock: number | null;
  orders: number | null;
  prices?: { read: number; saved: number; repriced: number; unresolved: number };
  lookups?: { known: number; found: number; missing: number };
  /** Up to 20 failed changes. */
  failures: { listing_id: number; error: string | null }[];
  response?: { applied: number; conflicts: number; orders_new: number; unmatched: unknown[] };
};

export type SyncStatus = {
  market: SyncMarket;
  state: SyncState;
  phase: SyncPhase | null;
  /** The market's window waits for the user (log in, a check that needs a human). */
  needs_user: boolean;
  started_at: string | null;
  finished_at: string | null;
  summary: RunSummary | null;
  error: string | null;
};

export type SyncRuns = Record<SyncMarket, SyncStatus>;

export const getSyncRuns = () => request<SyncRuns>("GET", "sync/run/");

/**
 * Starts the sync of a market; when its sync is already running (409 busy) answers the status of both instead of
 * failing. A busy market whose sync is not running is held by a shipment: that fails with the server's explanation.
 */
export async function startSyncRun(market: SyncMarket): Promise<SyncRuns> {
  try {
    const status = await request<SyncStatus>("POST", `sync/run/?market=${market}`);
    return { ...(await getSyncRuns()), [market]: status };
  } catch (err) {
    if (err instanceof ApiError && err.status === 409 && err.code === "busy") {
      const runs = await getSyncRuns();
      if (runs[market].state === "running") return runs;
    }
    throw err;
  }
}
