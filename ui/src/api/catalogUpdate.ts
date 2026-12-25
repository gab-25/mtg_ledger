// /api/catalog/update/: the catalog download and import job (Scryfall bulk, CardTrader, the scan index).
import { ApiError, request } from "./client";

export type JobState = "idle" | "running" | "done" | "failed";
export type JobPhase = "sets" | "download" | "cardtrader" | "import" | "images" | "index";

export type JobStatus = {
  state: JobState;
  phase: JobPhase | null;
  /** Progress inside the phase; during `download` both are bytes, during `images` and `index` they count images and cards. */
  done: number;
  total: number | null;
  started_at: string | null;
  finished_at: string | null;
  /** One line per result; lines starting with "WARNING:" are warnings. */
  report: string[];
  error: string | null;
  /** When the catalog was last imported (kept across restarts), null if never. */
  last_updated_at: string | null;
};

export const getCatalogUpdate = () => request<JobStatus>("GET", "catalog/update/");

/** Starts the update; when one is already running (409 busy) answers that one's status instead of failing. */
export async function startCatalogUpdate(): Promise<JobStatus> {
  try {
    return await request<JobStatus>("POST", "catalog/update/");
  } catch (err) {
    if (err instanceof ApiError && err.status === 409 && err.code === "busy") return getCatalogUpdate();
    throw err;
  }
}
