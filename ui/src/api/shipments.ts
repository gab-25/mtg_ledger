// /api/shipments/: parcels after they leave the shop (one per shipped order). No tracking provider yet: the status
// comes from dates (expected_by), the market state and what the seller marks.
import type { Market } from "../components/MarketBadge";
import type { Done } from "./account";
import { request } from "./client";

export type ShipmentStatus = "in_transit" | "delivered" | "late" | "no_tracking" | "returned";
export type ShipmentsTab = "in_transit" | "delivered" | "problems" | "returned";

export type Shipment = {
  id: number;
  order_id: number;
  order_code: string;
  market: Market;
  buyer_username: string;
  buyer_name: string;
  buyer_email: string;
  ship_city: string;
  ship_country_code: string;
  carrier: string;
  shipping_method: string;
  tracking_code: string;
  tracked: boolean;
  shipped_at: string | null;
  expected_by: string | null;
  delivered_at: string | null;
  returned_at: string | null;
  postage_cost: string | null;
  note: string;
  total: string | null;
  status: ShipmentStatus;
  days_since_shipped: number | null;
};

export type Shipments = {
  tab: ShipmentsTab;
  market: string;
  tabs: { key: ShipmentsTab; label: string; count: number }[];
  kpis: {
    in_transit: number;
    in_transit_by_market: Record<Market, number>;
    delivered_30d: number;
    /** Delivered by the expected date, over the last 30 days' deliveries, e.g. "98.6" (no % sign); null with none. */
    on_time_pct: string | null;
    problems: number;
    value_at_risk: string | null;
    postage_30d: string | null;
    postage_per_order: string | null;
  };
  results: Shipment[];
  count: number;
  page: number;
  num_pages: number;
};

export type ShipmentChanges = Partial<{ carrier: string; tracking_code: string; postage_cost: string; note: string; delivered: boolean; returned: boolean }>;

/** The shipments of a tab, filtered, ordered and paged by the page's validated search (`tab`, `market`, column params, `page`). */
export function getShipments(params: URLSearchParams) {
  const query = params.toString();
  return request<Shipments>("GET", `shipments/${query ? `?${query}` : ""}`);
}
export const updateShipment = (id: number, data: ShipmentChanges) => request<Done>("PATCH", `shipments/${id}/`, data);
