// /api/sync/: conflicts to resolve and the activity log. Starting a sync is /api/sync/run/ (api/syncRun.ts).
import type { Done } from "./account";
import { request } from "./client";

export type Connection = {
  connected: boolean;
  status: "ok" | "error" | "never" | "off";
  handle: string;
  last_sync: string | null;
  orders_synced_at: string | null;
  open_conflicts: number;
};

export type Conflict = {
  id: number;
  name: string;
  set_code: string;
  condition: string;
  language: string;
  local_value: string;
  remote_value: string;
};

export type LogEntry = { created_at: string; level: string; level_label: string; message: string };

/** pending_changes: listings to publish with a price; unpriced: those waiting for one (absent from older servers). */
export type SyncData = {
  pending_changes: number;
  unpriced?: number;
  connection: Connection;
  conflicts: Conflict[];
  log: LogEntry[];
};

/** The sync state; `params` (the conflicts table's search, ordering and column filters) narrow `conflicts` only. */
export function getSync(params?: URLSearchParams) {
  const query = params?.toString();
  return request<SyncData>("GET", `sync/${query ? `?${query}` : ""}`);
}
export const resolveConflict = (id: number, keep: "ledger" | "remote") =>
  request<Done>("POST", `sync/conflicts/${id}/resolve/`, { keep });
