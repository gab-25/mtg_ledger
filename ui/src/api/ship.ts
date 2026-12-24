// /api/orders/ship/: marking orders shipped on their markets (Cardmarket, CardTrader) as a backend job.
import { request } from "./client";
import type { Market } from "./sale";

export type ShipState = "idle" | "running" | "done" | "failed";

export type ShipRequest = { id: number; tracking_code: string };

export type ShipResult = {
  /** The order's id in the app. */
  id: number;
  market: Market | null;
  ok: boolean;
  error: string | null;
};

export type ShipStatus = {
  state: ShipState;
  done: number;
  total: number;
  results: ShipResult[];
  /** The market's window waits for the user (log in, a check that needs a human). */
  needs_user: boolean;
  started_at: string | null;
  finished_at: string | null;
  error: string | null;
};

export const getShip = () => request<ShipStatus>("GET", "orders/ship/");

/** Starts the shipment; a 409 `busy` (a sync of the market, or another shipment, is running) is thrown as an ApiError. */
export const startShip = (orders: ShipRequest[]) => request<ShipStatus>("POST", "orders/ship/", { orders });
