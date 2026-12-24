/** The search params of the routes (zod): flat strings as the API gets them, only pages and pks as numbers. */
import { z } from "zod";

/** The inventory's views (`?view=`), in the order of its tabs. */
export const INVENTORY_VIEWS = ["all", "not_listed", "stale", "bulk"] as const;

/** A real calendar date, `YYYY-MM-DD`. */
export function isYmd(value: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value)) return false;
  const date = new Date(`${value}T00:00:00Z`);
  return !Number.isNaN(date.getTime()) && date.toISOString().slice(0, 10) === value;
}

const ymd = z.string().refine(isYmd).optional().catch(undefined);

/** The sortable keys of each table, as the API takes them (`ordering=<key>` / `-<key>`). */
export const COLLECTION_ORDERING = [
  "name", "cond", "lang", "location", "lot", "qty", "cost", "margin", "listing", "added",
] as const;
export const CATALOG_ORDERING = ["name", "year", "stock", "sold"] as const;
export const LISTING_ORDERING = ["name", "market", "qty", "price", "market_price", "vs_market", "listed", "status"] as const;
export const ORDER_ORDERING = ["code", "market", "buyer", "items", "value", "paid"] as const;
export const SHIPMENT_ORDERING = ["code", "market", "buyer", "shipped", "value", "expected"] as const;
export const LOT_ORDERING = ["code", "seller", "bought", "cards", "paid"] as const;
export const LOCATION_ORDERING = ["code", "capacity", "used", "free"] as const;
export const SYNC_ORDERING = ["name", "service"] as const;
export const RUN_ORDERING = ["started", "changes", "raised", "lowered", "delta", "blocked"] as const;
export const CHANGE_ORDERING = ["name", "market", "old", "new", "rule"] as const;
export const REPORT_SET_ORDERING = ["set", "units", "sales", "profit", "margin", "days"] as const;

const text = z.string().optional().catch(undefined);
/** A positive whole number (a page, a pk); anything else is no value. */
const id = z.coerce.number().int().positive().optional().catch(undefined);

/** The conditions and languages the API knows (`cond=`, `lang=`). */
export const CONDITIONS = ["M", "NM", "EX", "GD", "LP", "PL", "PO"] as const;
export const LANGUAGES = ["EN", "IT", "DE", "FR", "ES", "PT", "JP", "KO", "ZHS", "RU"] as const;
/** `foil=1,0`: foil, not foil, or both. */
const FOIL_VALUES = ["1", "0"] as const;
/** The statuses of a shipment (`status=` on Shipments) and of a purchase lot (`status=` on Purchases). */
export const SHIPMENT_STATUSES = ["in_transit", "delivered", "late", "no_tracking", "returned"] as const;
export const LOT_STATUSES = ["in_post", "received", "grading", "listing", "done"] as const;
/** The stages of an order (`stage=` on Orders) and what starts a repricing run (`trigger=` on its history). */
export const ORDER_STAGES = ["to_pack", "picking", "packed", "shipped", "issue"] as const;
export const REPRICING_TRIGGERS = ["manual", "sync", "adhoc"] as const;

/**
 * A comma-separated list (`?cond=NM,EX`) of the allowed values: the others are dropped, the rest kept in the order
 * given; none left is no value. (Param values of an enum column, as the API reads them.)
 */
export const enumList = (values: readonly string[]) =>
  z
    .string()
    .transform((value) => {
      const kept = value.split(",").filter((item) => values.includes(item));
      return kept.length ? kept.join(",") : undefined;
    })
    .optional()
    .catch(undefined);

/** A list of an open set (set codes, locations, lots, rarities, countries): any non-empty items are kept. */
const openList = z
  .string()
  .transform((value) => {
    const kept = value.split(",").filter(Boolean);
    return kept.length ? kept.join(",") : undefined;
  })
  .optional()
  .catch(undefined);

/** A number, negative or with a decimal point (an end of a range filter); anything else is no value. */
export const decimal = z
  .string()
  .regex(/^-?(\d+\.?\d*|\.\d+)$/)
  .optional()
  .catch(undefined);

/** `ordering=<key>` or `-<key>` for one of the table's sortable keys; anything else is no ordering. */
export const ordering = (keys: readonly string[]) =>
  z
    .string()
    .refine((value) => keys.includes(value.startsWith("-") ? value.slice(1) : value))
    .optional()
    .catch(undefined);

/** `<name>_min` and `<name>_max`, the two ends of a number range. */
const range = <K extends string>(name: K) =>
  ({ [`${name}_min`]: decimal, [`${name}_max`]: decimal }) as Record<`${K}_min` | `${K}_max`, typeof decimal>;

/** `<name>_from` and `<name>_to`, the two ends of a date range (`YYYY-MM-DD`). */
const dates = <K extends string>(name: K) =>
  ({ [`${name}_from`]: ymd, [`${name}_to`]: ymd }) as Record<`${K}_from` | `${K}_to`, typeof ymd>;

/**
 * The Inventory's query (`/<game>?…`): the view, the filters and the search the server is asked for, the page, and the
 * dialogs open over the list (`edit`, `sell`, `import`). Schemas live here, not in the pages: the route files import
 * them without pulling a page into the main chunk, and the pages import them without a cycle through their route.
 */
export const collectionSearch = z.object({
  view: z.enum(INVENTORY_VIEWS).catch("all").default("all"),
  location: openList,
  q: text,
  set: openList,
  kind: z.enum(["card", "sealed"]).optional().catch(undefined),
  category: text,
  cond: enumList(CONDITIONS),
  foil: enumList(FOIL_VALUES),
  lot: openList,
  lang: enumList(LANGUAGES),
  ...range("qty"),
  ...range("cost"),
  ...range("margin"),
  ...dates("added"),
  ordering: ordering(COLLECTION_ORDERING),
  page: id,
  edit: id,
  sell: id,
  import: id,
});

export type CollectionSearch = z.infer<typeof collectionSearch>;

/** The markets of the `?market=` filter. */
export const MARKET_CODES = ["cm", "ct"] as const;

/** `?market=`: composed into the schemas of the pages with the market filter (an unknown market is none). */
export const marketSearch = { market: z.enum(MARKET_CODES).optional().catch(undefined) };

/** `?market=cm,ct`: the markets of a table's Market column (a list; none: every market). */
export const marketListSearch = { market: enumList(MARKET_CODES) };

/** The Catalog's query: the search, its filters, the ordering, the page and the printing selected for the aside (`p`, its id). */
export const catalogSearch = z.object({
  q: text,
  set: text,
  number: text,
  rarity: openList,
  kind: z.enum(["card", "sealed"]).optional().catch(undefined),
  category: text,
  owned: z.enum(["1"]).optional().catch(undefined),
  ...range("year"),
  ...range("stock"),
  ...range("sold"),
  ordering: ordering(CATALOG_ORDERING),
  page: id,
  p: text,
});

export type CatalogSearch = z.infer<typeof catalogSearch>;

/** The listing statuses of the Listings page's `?status=` (none: all). */
export const LISTING_STATUSES = ["to_publish", "published", "paused", "error", "sold"] as const;

export const saleSearch = z.object({
  status: enumList(LISTING_STATUSES),
  /** The Underpriced tab: the active listings priced under their market price. */
  below_market: z.enum(["1"]).optional().catch(undefined),
  ...marketListSearch,
  q: text,
  set: openList,
  cond: enumList(CONDITIONS),
  lang: enumList(LANGUAGES),
  foil: enumList(FOIL_VALUES),
  ...range("qty"),
  ...range("price"),
  ...range("market_price"),
  ...range("vs_market"),
  ...dates("listed"),
  ordering: ordering(LISTING_ORDERING),
  sell: id,
});

export type SaleSearch = z.infer<typeof saleSearch>;

/** The periods of the Overview's sales figures; 30d is the default (not in the URL). */
export const OVERVIEW_PERIODS = ["7d", "30d", "qtd", "ytd"] as const;
export const DEFAULT_PERIOD = "30d";

export const overviewSearch = z.object({
  period: z.enum(OVERVIEW_PERIODS).catch(DEFAULT_PERIOD).default(DEFAULT_PERIOD),
  ...marketSearch,
});

export type OverviewSearch = z.infer<typeof overviewSearch>;

/** The ranges of the Reports page; 30d is the default (not in the URL). */
export const REPORT_RANGES = ["30d", "quarter", "ytd", "12m", "custom"] as const;
export const DEFAULT_RANGE = "30d";

export const reportsSearch = z.object({
  range: z.enum(REPORT_RANGES).catch(DEFAULT_RANGE).default(DEFAULT_RANGE),
  from: ymd,
  to: ymd,
  ...marketSearch,
  set: text,
  ...range("units"),
  ...range("sales"),
  ...range("profit"),
  ...range("margin"),
  ...range("days"),
  ordering: ordering(REPORT_SET_ORDERING),
});

export type ReportsSearch = z.infer<typeof reportsSearch>;

/** The Orders' tabs (`?tab=`); the first is the default (not in the URL). */
export const ORDER_TABS = ["to_pack", "packed", "shipped", "issues"] as const;
export const DEFAULT_ORDER_TAB = "to_pack";

/** The Orders' query: the tab, the market and the order shown in the aside (`order`, its pk). */
export const ordersSearch = z.object({
  tab: z.enum(ORDER_TABS).catch(DEFAULT_ORDER_TAB).default(DEFAULT_ORDER_TAB),
  ...marketListSearch,
  code: text,
  buyer: text,
  country: openList,
  ...range("items"),
  ...range("value"),
  shipping: text,
  ...dates("paid"),
  stage: enumList(ORDER_STAGES),
  ordering: ordering(ORDER_ORDERING),
  order: id,
});

export type OrdersSearch = z.infer<typeof ordersSearch>;

/** The Shipments' tabs (`?tab=`); the first is the default (not in the URL). */
export const SHIPMENT_TABS = ["in_transit", "delivered", "problems", "returned"] as const;
export const DEFAULT_SHIPMENT_TAB = "in_transit";

/** The Shipments' query: the tab, the market, the page and the shipment shown in the aside (`shipment`, its pk). */
export const shipmentsSearch = z.object({
  tab: z.enum(SHIPMENT_TABS).catch(DEFAULT_SHIPMENT_TAB).default(DEFAULT_SHIPMENT_TAB),
  ...marketListSearch,
  code: text,
  buyer: text,
  carrier: text,
  ...dates("shipped"),
  ...range("value"),
  ...dates("expected"),
  status: enumList(SHIPMENT_STATUSES),
  ordering: ordering(SHIPMENT_ORDERING),
  page: id,
  shipment: id,
});

export type ShipmentsSearch = z.infer<typeof shipmentsSearch>;

/** The print views' query (`?ids=5,7`): the pks are read, and the bad ones dropped, by the views (`idsParam`). */
export const printSearch = z.object({
  ids: text,
});

export type PrintSearch = z.infer<typeof printSearch>;

/** A dialog's param that also opens the "new" form: `?rule=new`, `?purchase=new`, or the pk to edit. */
const idOrNew = z.union([z.literal("new"), id]).optional().catch(undefined);

/** The Repricing rules' query: the rule dialog, `new` or the rule's pk. */
export const repricingSearch = z.object({
  rule: idOrNew,
});

export type RepricingSearch = z.infer<typeof repricingSearch>;

/** The history's query (the runs table): its column filters and ordering. */
export const repricingHistorySearch = z.object({
  ...dates("started"),
  trigger: enumList(REPRICING_TRIGGERS),
  ...range("changes"),
  ...range("raised"),
  ...range("lowered"),
  ...range("delta"),
  ...range("blocked"),
  ordering: ordering(RUN_ORDERING),
});

export type RepricingHistorySearch = z.infer<typeof repricingHistorySearch>;

/** The filters of a change table (the preview, a run), around its Market column: before it, and after it. */
const changeFiltersBefore = {
  q: text,
  name: text,
  set: openList,
  cond: enumList(CONDITIONS),
  lang: enumList(LANGUAGES),
  foil: enumList(FOIL_VALUES),
};
const changeFiltersAfter = {
  ...range("old"),
  ...range("new"),
  rule: text,
  blocked: enumList(["1"]),
  ordering: ordering(CHANGE_ORDERING),
};

/** The full preview's query: the market, the column filters, the ordering and the page. */
export const repricingPreviewSearch = z.object({
  ...marketListSearch,
  ...changeFiltersBefore,
  ...changeFiltersAfter,
  page: id,
});

export type RepricingPreviewSearch = z.infer<typeof repricingPreviewSearch>;

/** A run's query: the column filters and ordering of its changes, and their page. */
export const repricingRunSearch = z.object({
  ...changeFiltersBefore,
  ...marketListSearch,
  ...changeFiltersAfter,
  page: id,
});

export type RepricingRunSearch = z.infer<typeof repricingRunSearch>;

/** The Purchases' tabs (`?tab=`); the first is the default (not in the URL). */
export const PURCHASE_TABS = ["all", "to_grade", "listing", "done"] as const;
export const DEFAULT_PURCHASE_TAB = "all";

/** The Purchases' query: the tab, the page, the lot shown in the aside (`lot`, its pk) and the new purchase dialog. */
export const purchasesSearch = z.object({
  tab: z.enum(PURCHASE_TABS).catch(DEFAULT_PURCHASE_TAB).default(DEFAULT_PURCHASE_TAB),
  code: text,
  seller: text,
  ...dates("bought"),
  ...range("cards"),
  ...range("paid"),
  status: enumList(LOT_STATUSES),
  ordering: ordering(LOT_ORDERING),
  page: id,
  lot: id,
  purchase: idOrNew,
});

export type PurchasesSearch = z.infer<typeof purchasesSearch>;

/** The camera's query: `?debug=1` shows the autoscan's live metrics (any other value is none). */
export const cameraSearch = z.object({
  debug: z.enum(["1"]).optional().catch(undefined),
});

export type CameraSearch = z.infer<typeof cameraSearch>;

/** The login's query: where to go after signing in (checked by `safeNext` before use). */
export const loginSearch = z.object({
  next: z.string().optional().catch(undefined),
});

export type LoginSearch = z.infer<typeof loginSearch>;

/** The Locations' query: the column filters and the ordering. */
export const locationsSearch = z.object({
  code: text,
  ...range("capacity"),
  ...range("used"),
  ...range("free"),
  note: text,
  ordering: ordering(LOCATION_ORDERING),
});

export type LocationsSearch = z.infer<typeof locationsSearch>;

/** The Sync page's conflicts table: the search, the column filters and the ordering. */
export const syncSearch = z.object({
  q: text,
  name: text,
  service: enumList(MARKET_CODES),
  ledger: text,
  remote: text,
  ordering: ordering(SYNC_ORDERING),
});

export type SyncSearch = z.infer<typeof syncSearch>;
