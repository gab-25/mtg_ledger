// /api/sync/run/: the sync of the market (CardTrader) as a backend job.
import { ApiError, request } from "./client";

export type SyncState = "idle" | "running" | "done" | "failed";
export type SyncPhase = "prices" | "plan" | "apply" | "report";

export type RunSummary = {
  run_id: string;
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
  state: SyncState;
  phase: SyncPhase | null;
  /** The user must act: fix the CardTrader token in Settings. */
  needs_user: boolean;
  started_at: string | null;
  finished_at: string | null;
  summary: RunSummary | null;
  error: string | null;
};

export const getSyncRun = () => request<SyncStatus>("GET", "sync/run/");

/**
 * Starts the sync; when one is already running (409 busy) answers its status instead of failing. A busy answer
 * while no sync runs means a shipment holds the lock: that fails with the server's explanation.
 */
export async function startSyncRun(): Promise<SyncStatus> {
  try {
    return await request<SyncStatus>("POST", "sync/run/");
  } catch (err) {
    if (err instanceof ApiError && err.status === 409 && err.code === "busy") {
      const status = await getSyncRun();
      if (status.state === "running") return status;
    }
    throw err;
  }
}
