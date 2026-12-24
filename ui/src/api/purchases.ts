// /api/purchases/: purchase lots (collections, buylist buys, restocks, trade-ins), what was paid and how far along they are.
import type { Market } from "../components/MarketBadge";
import type { Done } from "./account";
import { request } from "./client";

export type PurchaseType = "collection" | "buylist" | "restock" | "trade_in";
export type PaidBy = "cash" | "bank_transfer" | "paypal" | "card" | "store_credit" | "other";
export type LotStatus = "in_post" | "received" | "grading" | "listing" | "done";
export type PurchaseTab = "all" | "to_grade" | "listing" | "done";

/** What the seller enters for a lot (create and PATCH). Money as "0.00" strings, `bought_on` as YYYY-MM-DD. */
export type LotFields = {
  type: PurchaseType;
  seller: string;
  where: string;
  cards_estimate: number | null;
  price_paid: string;
  paid_by: PaidBy;
  bought_on: string;
  next_step: string;
  status: LotStatus;
  notes: string;
};

/** A row of the list: the lot and what is computed from its items. */
export type LotRow = Omit<LotFields, "notes"> & {
  id: number;
  /** "PL-0001", a sequence per user. */
  code: string;
  /** Copies of the lot's items, or `cards_estimate` before any card is added. */
  cards: number | null;
  created_at: string;
};

export type LotProgress = { sorted: number; graded: number; priced: number; listed: number; total: number };

export type Attachment = { id: number; name: string; url: string; uploaded_at: string };

export type LotDetail = LotRow & {
  notes: string;
  attachments: Attachment[];
  progress: LotProgress;
  /** Items of the lot without an active listing. */
  unlisted: number;
};

export type Purchases = {
  tab: PurchaseTab;
  tabs: { key: PurchaseTab; label: string; count: number }[];
  kpis: {
    spent_30d: string;
    lots_30d: number;
    cards_30d: number;
    /** Lots in the post, received or grading, and their cards. */
    waiting: number;
    waiting_cards: number;
  };
  results: LotRow[];
  count: number;
  page: number;
  num_pages: number;
};

/** The lots of a tab, filtered, ordered and paged by the page's validated search (`tab`, column params, `page`). */
export function getPurchases(params: URLSearchParams) {
  const query = params.toString();
  return request<Purchases>("GET", `purchases/${query ? `?${query}` : ""}`);
}
export const getPurchase = (id: number) => request<LotDetail>("GET", `purchases/${id}/`);
export const createPurchase = (data: Omit<LotFields, "status"> & { status?: LotStatus }) =>
  request<Done & { id: number; code: string }>("POST", "purchases/", data);
export const updatePurchase = (id: number, data: Partial<LotFields>) => request<Done>("PATCH", `purchases/${id}/`, data);
export const deletePurchase = (id: number) => request<Done>("DELETE", `purchases/${id}/`);
export function uploadAttachment(id: number, file: File) {
  const form = new FormData();
  form.append("file", file);
  return request<Done & { attachment?: Attachment }>("POST", `purchases/${id}/attachments/`, form);
}
export const deleteAttachment = (id: number, attachmentId: number) =>
  request<Done>("DELETE", `purchases/${id}/attachments/${attachmentId}/`);
/** Lists the lot's unlisted items at the prices the repricing rules quote (published at the next sync). */
export const listLot = (id: number, markets: Market[]) => request<Done>("POST", `purchases/${id}/list/`, { markets });
/** The code the next lot will get (the new purchase dialog's footer). */
export const getNextCode = () => request<{ code: string }>("GET", "purchases/next-code/");
