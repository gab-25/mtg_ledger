// /api/orders/: the sale orders from Cardmarket and CardTrader, their packing list (the sync imports them; the app marks them shipped on the markets).
import type { BadgeData } from "./types";
import type { Done } from "./account";
import { request } from "./client";
import type { Market } from "./sale";

export type OrderRow = {
  id: number;
  code: string;
  market: Market;
  /** The order's id on its market (what the app uses to mark it shipped there). */
  market_order_id: string;
  packing_number: number | null;
  can_ship: boolean;
  buyer_username: string;
  /** The buyer's real name, "" when the market doesn't give it. */
  buyer_name: string;
  via_cardtrader_zero: boolean;
  ship_city: string;
  ship_country_code: string;
  shipping_method: string;
  tracked: boolean;
  size: number;
  sent_at: string | null;
  paid_at: string | null;
  total: string | null;
  /** The money of the order, null when the market doesn't say: articles, shipping paid by the buyer, the market's
   * fee (positive, taken off) and what is left to the seller. */
  items_total: string | null;
  shipping_cost: string | null;
  market_fee: string | null;
  net: string | null;
  badge: BadgeData;
  /** Where the order is in the shop: the server computes it from picks, packing, the market state and issues. */
  stage: OrderStage;
  /** Shipping deadline status (null once shipped). */
  due: "overdue" | "today" | "ok" | null;
  due_by: string | null;
  picked_count: number;
  /** Copies in the order. */
  items_count: number;
  packed_at: string | null;
  /** A problem noted by the seller ("" when none). */
  issue_note: string;
};

export type OrderStage = "to_pack" | "picking" | "packed" | "shipped" | "issue";
export type OrdersTab = "to_pack" | "packed" | "shipped" | "issues";

export type Orders = {
  tab: string;
  market: string;
  stats: { to_ship: number; items_to_ship: number; shipped_month: number; revenue_month: string; shipped_today: number };
  tabs: { key: string; label: string; count: number }[];
  orders_synced_at: string | null;
  results: OrderRow[];
};

export type OrderItem = {
  id: number;
  name: string;
  expansion: string;
  foil: boolean;
  condition: string;
  language: string;
  quantity: number;
  price: string | null;
  item_pk: number | null;
  /** Storage location of the linked collection item ("" when none); the server sorts items by it. */
  location: string;
  picked: boolean;
};

export type OrderDetail = OrderRow & {
  state: string;
  state_label: string;
  address_lines: string[];
  ship_note: string;
  buyer_email: string;
  buyer_phone: string;
  max_shipping_days: number | null;
  tracking_code: string;
  items: OrderItem[];
  /** The next order to pack after this one (to-pack order), null when none. */
  next_id: number | null;
};

export type PickListLine = {
  location: string; name: string; expansion: string; condition: string; language: string; foil: boolean;
  quantity: number; orders: string[]; picked: boolean;
};
export type PickList = { orders: { id: number; code: string; market: Market }[]; lines: PickListLine[] };
/** Packing slips: the sender (the profile's shop name, "" when unset) and the orders. */
export type Slips = { business: { shop_name: string }; orders: OrderDetail[] };

/** The orders of a tab (`tab`), filtered and ordered by the columns' params (the page's validated search). */
export function getOrders(params: URLSearchParams) {
  const query = params.toString();
  return request<Orders>("GET", `orders/${query ? `?${query}` : ""}`);
}
export const getOrder = (pk: number) => request<OrderDetail>("GET", `orders/${pk}/`);
const ids = (list: number[]) => `?ids=${list.join(",")}`;
export const setPicked = (pk: number, itemId: number, picked: boolean) =>
  request<{ picked_count: number; items_count: number; stage: OrderStage }>("PATCH", `orders/${pk}/items/${itemId}/`, { picked });
/** Fails unless every item is picked, or `force`. */
export const packOrder = (pk: number, force = false) => request<Done & { next_id: number | null }>("POST", `orders/${pk}/pack/`, { force });
export const unpackOrder = (pk: number) => request<Done>("POST", `orders/${pk}/unpack/`);
/** A blank note clears the issue. */
export const reportIssue = (pk: number, note: string) => request<Done>("POST", `orders/${pk}/issue/`, { note });
export const getPickList = (list: number[]) => request<PickList>("GET", `orders/pick-list/${ids(list)}`);
export const getSlips = (list: number[]) => request<Slips>("GET", `orders/slips/${ids(list)}`);
