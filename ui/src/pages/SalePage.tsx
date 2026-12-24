import { useQuery } from "@tanstack/react-query";
import type { ColumnDef } from "@tanstack/react-table";
import { useMemo, useState } from "react";
import { PlainLink } from "@/router/PlainLink";
import { getRouteApi } from "@tanstack/react-router";
import { CONDITIONS, LANGUAGES, LISTING_STATUSES, type SaleSearch } from "@/router/schemas";
import { toParams, withFilter } from "@/router/search";
import { parseList } from "@/table/params";
import { useSearchBox } from "@/table/useSearchBox";
import { hasColumnFilters } from "@/table/useTableSearch";
import { useAction } from "../actions";
import type { MarketStatus } from "../api/account";
import {
  bulkListings, getListings, type BulkListingAction, type ListingStats, type Listings, type Market, type SaleRow,
} from "../api/sale";
import type { Msg } from "@/api/types";
import DataTable, { TableFoot, type FilterSpec } from "../components/DataTable";
import SearchBox from "../components/SearchBox";
import FoilTag from "../components/FoilTag";
import { PencilIcon } from "../components/icons";
import MarketBadge, { marketName } from "../components/MarketBadge";
import PageState from "../components/PageState";
import StatusPill, { tabClass, type Tone } from "../components/StatusPill";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { cn } from "@/lib/utils";
import { euro, intcomma, naturalday, naturaltime, pluralize } from "../format";
import { useDocumentTitle } from "../hooks/useDocumentTitle";
import { useGame } from "../game";
import { useMe } from "../hooks/useMe";
import MarketPrices from "../components/MarketPrices";
import ListingDialog, { readingsOf } from "./ListingDialog";
import { MARKETS } from "./MarketFilter";
import RepriceDialog, { type RepriceRow } from "./RepriceDialog";
import { DIALOG_STATE, useDialogParam } from "../hooks/useDialogParam";

/** The search that opens a listing's dialog (`?sell=`). */
type OpenSell = ReturnType<typeof useDialogParam>["open"];

/** The API's badge tones (Badge variants) as the mockup's status pills. */
const PILL_TONES: Record<string, Tone> = { live: "ok", ok: "ok", pending: "warn", gold: "info", danger: "bad", neutral: "off" };
/** The listing statuses as pills (the badge tone for any other). */
const STATUS_TONES: Record<string, Tone> = { published: "ok", to_publish: "warn", paused: "off", error: "bad", sold: "off" };

function Status({ row }: { row: SaleRow }) {
  return <StatusPill tone={STATUS_TONES[row.status] ?? PILL_TONES[row.badge.tone] ?? "off"}>{row.badge.label}</StatusPill>;
}

/** The tabs: a status (`?status=`), Underpriced (`?below_market=1`: the active listings priced under their market
 * price, whatever their status) or All (neither). */
type TabKey = "published" | "below_market" | "to_publish" | "paused" | "error" | "";
const TABS: [key: TabKey, label: string][] = [
  ["published", "Live"], ["below_market", "Underpriced"], ["to_publish", "To publish"], ["paused", "Paused"],
  ["error", "Errors"], ["", "All"],
];

/** The search of a tab: its status or the Underpriced filter, never both. */
const tabSearch = (key: TabKey): Partial<SaleSearch> => key === "below_market"
  ? { status: undefined, below_market: "1" }
  : { status: (key || undefined) as SaleSearch["status"], below_market: undefined };

/** The status column's filter options (the API's labels). */
const STATUS_LABELS: Record<(typeof LISTING_STATUSES)[number], string> = {
  published: "Published", to_publish: "To publish", paused: "Paused", error: "Error", sold: "Sold",
};
const STATUS_FILTER: FilterSpec = {
  kind: "enum", param: "status", label: "Status", options: LISTING_STATUSES.map((value) => ({ value, label: STATUS_LABELS[value] })),
};
const MARKET_FILTER: FilterSpec = {
  kind: "enum", param: "market", label: "Market", options: MARKETS.map((value) => ({ value, label: marketName(value) })),
};
const choices = (values: readonly string[]) => values.map((value) => ({ value, label: value }));
/** The Card column's filters; the sets offered are the ones of every listing (and of the filter). */
const cardFilters = (sets: string[]): FilterSpec[] => [
  { kind: "enum", param: "set", label: "Set", options: choices(sets), ignoreCase: true },
  { kind: "enum", param: "cond", label: "Condition", options: choices(CONDITIONS) },
  { kind: "enum", param: "lang", label: "Language", options: choices(LANGUAGES) },
  { kind: "enum", param: "foil", label: "Foil", options: [{ value: "1", label: "Foil" }, { value: "0", label: "Non-foil" }] },
];

const route = getRouteApi("/_app/$game/sale");
/** Where the page's links start from: `to="."` is the Listings with another query. */
const FROM = "/$game/sale";

/** A listing is an item on a market: the row's key. */
const keyOf = (r: Pick<SaleRow, "item_id" | "market">) => `${r.item_id}:${r.market}`;

/** Why the market rejected the listing, under the card (a product not found shows as its issue instead). */
function ErrorMessage({ row }: { row: SaleRow }) {
  if (row.status !== "error" || !row.error_message || row.market_issue) return null;
  return <span className="text-[11.5px] text-danger">{row.error_message}</span>;
}

/** Why the extension found no product or price for the listing on its market (the closest ones are in its dialog). */
function IssueMessage({ row }: { row: SaleRow }) {
  if (!row.market_issue) return null;
  return (
    <span data-slot="market-issue" className="text-[11.5px] text-warn">
      Not found on {marketName(row.market)}: {row.market_issue.text}
    </span>
  );
}

/** The listing's price; none yet: a dash, priced by the next sync from the market. */
function YourPrice({ row }: { row: SaleRow }) {
  if (row.price === null) {
    return (
      <span className="inline-flex flex-col items-end">
        <span className="text-muted-foreground">—</span>
        <span className="font-sans text-[11px] font-normal whitespace-nowrap text-muted-foreground">priced at the next sync</span>
      </span>
    );
  }
  return <>{euro(row.price, 2)}</>;
}

/** The listing's price against its market price, as the server computed it: "−10.0%" in red under it, "+4.0%" in
 * green over it; a dash without a price or a market price. */
function VsMarket({ row }: { row: SaleRow }) {
  if (row.vs_market == null) return <span className="text-muted-foreground">—</span>;
  const pct = Number(row.vs_market);
  const text = Math.abs(pct).toFixed(1);
  const sign = Number(text) === 0 ? "" : pct > 0 ? "+" : "−";
  const tone = Number(text) === 0 ? undefined : pct < 0 ? "danger" : "ok";
  return <span data-tone={tone} className={tone === "danger" ? "text-danger" : tone === "ok" ? "text-ok" : undefined}>{sign}{text}%</span>;
}

/** The "Edit" button of a listing: its dialog over the list (every market of the item). */
function EditButton({ row, open }: { row: SaleRow; open: OpenSell }) {
  return (
    <Button asChild variant="ghost" size="sm" className="h-8 px-2">
      <PlainLink to="." search={open(row.item_id)} state={DIALOG_STATE} resetScroll={false}
        aria-label={`Edit ${row.name} on ${marketName(row.market)}`} title="Edit listing">
        <PencilIcon />
      </PlainLink>
    </Button>
  );
}

type Selection = { selected: ReadonlySet<string>; toggle: (key: string, on: boolean) => void; setAll: (on: boolean) => void };

const columns = (open: OpenSell, rows: SaleRow[], sel: Selection, sets: string[]): ColumnDef<SaleRow>[] => {
  const all = rows.length > 0 && rows.every((r) => sel.selected.has(keyOf(r)));
  const some = rows.some((r) => sel.selected.has(keyOf(r)));
  return [
    {
      id: "select", meta: { className: "w-8" },
      header: () => (
        <Checkbox aria-label="Select all listings" disabled={rows.length === 0}
          checked={all ? true : some ? "indeterminate" : false} onCheckedChange={(c) => sel.setAll(c === true)} />
      ),
      cell: ({ row: { original: r } }) => (
        <Checkbox aria-label={`Select ${r.name} on ${marketName(r.market)}`} checked={sel.selected.has(keyOf(r))}
          onCheckedChange={(c) => sel.toggle(keyOf(r), c === true)} />
      ),
    },
    {
      id: "card", header: "Card", meta: { sort: "name", filters: cardFilters(sets) },
      cell: ({ row: { original: r } }) => (
        <div className="flex flex-col">
          <span className="text-[13px] font-medium whitespace-nowrap">{r.name}{r.foil && <FoilTag />}</span>
          <span className="text-[11.5px] text-muted-foreground">{r.set_code} · {r.condition} · {r.language}</span>
          <ErrorMessage row={r} />
          <IssueMessage row={r} />
        </div>
      ),
    },
    { id: "market", header: "Market", meta: { sort: "market", filters: [MARKET_FILTER] }, cell: ({ row: { original: r } }) => <MarketBadge market={r.market} /> },
    { id: "qty", header: "Qty", accessorKey: "quantity", meta: { sort: "qty", filters: [{ kind: "range", param: "qty", label: "Qty" }], align: "right", className: "text-right font-mono text-[13px] tabular-nums" } },
    {
      id: "price", header: "Your price", meta: { sort: "price", filters: [{ kind: "range", param: "price", label: "Your price" }], align: "right", className: "text-right font-mono text-[13px] font-medium tabular-nums" },
      cell: ({ row: { original: r } }) => <YourPrice row={r} />,
    },
    {
      id: "market_price", header: "Market price", meta: { sort: "market_price", filters: [{ kind: "range", param: "market_price", label: "Market price" }], className: "text-[13px]" },
      cell: ({ row: { original: r } }) => <MarketPrices readings={readingsOf(r)} compact />,
    },
    {
      id: "vs_market", header: "vs market", meta: { sort: "vs_market", filters: [{ kind: "range", param: "vs_market", label: "vs market (%)" }], align: "right", className: "text-right font-mono text-[13px] font-medium tabular-nums" },
      cell: ({ row: { original: r } }) => <VsMarket row={r} />,
    },
    {
      id: "listed", header: "Listed", meta: { sort: "listed", filters: [{ kind: "dates", param: "listed", label: "Listed" }], className: "text-[12.5px] whitespace-nowrap text-muted-foreground" },
      cell: ({ row: { original: r } }) => (r.listed_at ? naturalday(r.listed_at) : "—"),
    },
    { id: "status", header: "Status", meta: { sort: "status", filters: [STATUS_FILTER] }, cell: ({ row: { original: r } }) => <Status row={r} /> },
    {
      id: "actions", header: () => <span className="sr-only">Actions</span>, meta: { align: "right", className: "w-12 text-right" },
      cell: ({ row: { original: r } }) => <EditButton row={r} open={open} />,
    },
  ];
};

/** "11,306 Cardmarket · 8,940 CardTrader": a stat of every market. */
function perMarket(byMarket: Listings["by_market"], value: (s: ListingStats) => string) {
  return MARKETS.map((m) => `${value(byMarket[m])} ${marketName(m)}`).join(" · ");
}

/** The KPI strip: one bordered box split in cells on a desktop, small cards on a phone. With every market each cell
 * shows the split per market; with one market its own numbers. */
function Kpis({ data, market }: { data: Listings; market: Market | "" }) {
  const stats = market ? data.by_market[market] : data.stats;
  const split = (value: (s: ListingStats) => string, fallback: string) => (market ? fallback : perMarket(data.by_market, value));
  const on = market ? `on ${marketName(market)}` : "";
  return (
    <section
      aria-label="Sales summary"
      className="grid grid-cols-[repeat(auto-fit,minmax(170px,1fr))] gap-0 overflow-hidden rounded-lg border border-line bg-card"
    >
      <Kpi label="Live listings" value={intcomma(stats.active)} sub={split((s) => intcomma(s.active), on)} />
      <Kpi label="Listed value" value={euro(stats.value, 0)} sub={split((s) => euro(s.value, 0), "at your prices")} />
      <Kpi label="Underpriced" value={intcomma(stats.below_market ?? 0)}
        sub={!stats.below_market ? "none under their market price" : split((s) => intcomma(s.below_market ?? 0), "under their market price")}
        tone={stats.below_market ? "danger" : undefined} />
      <Kpi label="To publish" value={intcomma(stats.to_publish)}
        sub={!stats.to_publish ? "all up to date" : split((s) => intcomma(s.to_publish), "changes waiting")}
        tone={stats.to_publish ? "warn" : undefined} />
    </section>
  );
}

const KPI_TONES = { warn: "text-warn", danger: "text-danger" } as const;

function Kpi({ label, value, sub, tone }: { label: string; value: string; sub: string; tone?: "warn" | "danger" }) {
  return (
    <div className="flex min-w-0 flex-col gap-1 border-r border-line bg-card px-4 py-3.5 last:border-r-0">
      <span className="text-muted-foreground text-[11px] font-semibold tracking-[.05em] uppercase">{label}</span>
      <span data-tone={tone} className={cn("truncate font-mono font-medium tabular-nums text-xl", tone && KPI_TONES[tone])}>{value}</span>
      <span className={cn("text-xs", tone ? KPI_TONES[tone] : "text-muted-foreground")}>{sub}</span>
    </div>
  );
}

/** The bulk actions on the selected listings: one call per market (the API takes item ids and a market). */
function bulkByMarket(rows: SaleRow[], action: BulkListingAction) {
  const markets = MARKETS.filter((m) => rows.some((r) => r.market === m));
  return Promise.all(markets.map((market) =>
    bulkListings({ ids: rows.filter((r) => r.market === market).map((r) => r.item_id), market, action }),
  )).then((results) => ({ messages: results.flatMap((r): Msg[] => r.messages) }));
}

/** The selected listings as the items the Reprice dialog takes: one per item, with its selected listings. */
export function repriceRows(rows: SaleRow[]): RepriceRow[] {
  const items = new Map<number, RepriceRow>();
  for (const r of rows) {
    const item = items.get(r.item_id) ?? { id: r.item_id, quantity: 0, listing_price: null, listings: [] };
    item.quantity = Math.max(item.quantity, r.quantity);
    if (r.price !== null && (item.listing_price === null || Number(r.price) < Number(item.listing_price))) item.listing_price = r.price;
    item.listings.push({ market: r.market, status: r.status, price: r.price });
    items.set(r.item_id, item);
  }
  return [...items.values()];
}

/** The dark bar over the table while listings are selected: Reprice…, Pause, Resume, Delete. */
function BulkBar({ game, rows, onDone }: { game: string; rows: SaleRow[]; onDone: () => void }) {
  const [reprice, setReprice] = useState(false);
  const run = useAction((action: BulkListingAction) => bulkByMarket(rows, action));
  const act = (action: BulkListingAction) => run.mutate(action, { onSuccess: onDone });
  function confirmDelete() {
    if (window.confirm(`Delete ${rows.length} ${pluralize(rows.length, "listing", "listings")}?`)) act("delete");
  }
  const btn = "min-h-8 rounded-[5px] border-bar-line bg-bar-btn px-3 text-[12.5px] font-normal text-white hover:border-bar-line hover:bg-bar-line hover:text-white";
  return (
    <div role="toolbar" aria-label="Bulk actions" className="flex flex-wrap items-center gap-3 rounded-lg bg-bar px-3 py-2 text-[13px] text-white">
      <span className="font-semibold">{rows.length} selected</span>
      <div className="ml-auto flex flex-wrap gap-1.5">
        <Button variant="primary" size="sm" className="min-h-8 rounded-[5px] px-3 text-[12.5px]" disabled={run.isPending}
          onClick={() => setReprice(true)}>Reprice…</Button>
        <Button size="sm" className={btn} disabled={run.isPending} onClick={() => act("pause")}>Pause</Button>
        <Button size="sm" className={btn} disabled={run.isPending} onClick={() => act("resume")}>Resume</Button>
        <Button size="sm" className={btn} disabled={run.isPending} onClick={confirmDelete}>Delete</Button>
      </div>
      <RepriceDialog game={game} rows={repriceRows(rows)} open={reprice} close={() => setReprice(false)} onDone={onDone} />
    </div>
  );
}

const NO_KEYS: ReadonlySet<string> = new Set();

/** ListingsSyncError: CardTrader failing (or never synced) means these listings aren't kept in sync. */
function SyncBanner({ market }: { market: MarketStatus | undefined }) {
  const game = useGame();
  const failed = market?.connected && market.status === "error";
  if (market?.connected && !failed) return null;
  const since = failed && market.last_sync ? ` Last sync ${naturaltime(market.last_sync)}.` : "";
  return (
    <div
      role="alert"
      data-variant={failed ? "error" : "warning"}
      className={cn(
        "flex flex-wrap items-center gap-3 rounded-lg border px-3.5 py-3 text-[13.5px]",
        failed ? "border-danger bg-danger-bg text-danger-hi" : "border-warn-line bg-warn-bg text-warn",
      )}
    >
      <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true" className="flex-none">
        <path d="M12 3 2 20h20zM12 10v4M12 17h.01" />
      </svg>
      <span className="min-w-0 flex-[1_1_400px]">
        {failed ? (
          <><b>CardTrader stopped syncing.</b> The last sync failed, so your listings there keep their old prices and stock until you reconnect.{since}</>
        ) : (
          <><b>CardTrader is not connected.</b> Listings stay here and are not published until you sync it with the CardLedger extension in a logged-in CardTrader tab.</>
        )}
      </span>
      <PlainLink
        to="/$game/account" params={{ game }} hash="markets"
        className={cn(
          "inline-flex h-9 items-center rounded-md px-3.5 font-semibold no-underline",
          failed ? "bg-danger text-primary-foreground hover:text-primary-foreground"
            : "bg-primary text-primary-foreground hover:bg-primary-hi hover:text-primary-foreground",
        )}
      >
        {failed ? "Reconnect CardTrader" : "Connect CardTrader"}
      </PlainLink>
    </div>
  );
}

/** Listings (was ledger/sale.html): what is on sale on Cardmarket and CardTrader. */
export default function SalePage() {
  useDocumentTitle("Listings");
  const game = useGame();
  const search = route.useSearch();
  const { sell: _sell, ...filters } = search;
  const params = toParams(filters);
  const markets = parseList(search.market);
  const market = markets.length === 1 ? (markets[0] as Market) : ""; // per-market KPIs only for exactly one market
  const query = useQuery({
    queryKey: ["listings", game, params.toString()], queryFn: () => getListings(game, params),
    placeholderData: (prev, prevQuery) => (prevQuery?.queryKey[1] === game ? prev : undefined),
  });
  const me = useMe();
  const { open } = useDialogParam("sell");
  const q = search.q ?? "";
  const searchBox = useSearchBox(q);
  // The selected listings belong to one list (game and filters): another list starts with none.
  const listKey = `${game}|${params.toString()}`;
  const [selection, setSelection] = useState<{ key: string; ids: ReadonlySet<string> }>({ key: "", ids: NO_KEYS });
  const selected = selection.key === listKey ? selection.ids : NO_KEYS;
  // The sets offered are those of every listing (the unfiltered list, as the Overview caches it), so a filter
  // never narrows its own options; plus the ones selected, as set codes (a legacy link may have them lower-case).
  const every = useQuery({ queryKey: ["listings", game, ""], queryFn: () => getListings(game, new URLSearchParams()) });
  const allRows = every.data?.results;
  const sets = useMemo(
    () => [...new Set([...(allRows ?? []).map((r) => r.set_code), ...parseList(search.set).map((s) => s.toUpperCase())])].sort(),
    [allRows, search.set],
  );
  if (!query.data) return <PageState error={query.error} />;
  const { results: rows } = query.data;
  const statuses = parseList(search.status);
  // A tab is active for exactly one status, for Underpriced alone, or for neither (All).
  const active: string | null = search.below_market
    ? (statuses.length ? null : "below_market")
    : statuses.length > 1 ? null : (statuses[0] ?? "");
  const extraChips = q ? [{ label: `Search: ${q}`, clear: { q: undefined } }] : undefined;
  const cardtrader = me.data?.markets.find((m) => m.code === "ct");
  const synced = (me.data?.markets ?? []).filter((m) => m.last_sync);
  const { below_market: _below, ...listFilters } = Object.fromEntries(params);
  const filtered = hasColumnFilters(listFilters);
  const empty = search.below_market && !filtered ? "No listing is priced under its market price."
    : filtered || search.below_market ? "No listings match these filters." : <>No listings yet. Press “Sell” on a card of your <PlainLink to="/$game/inventory" params={{ game }}>inventory</PlainLink>.</>;
  const setSelected = (ids: ReadonlySet<string>) => setSelection({ key: listKey, ids });
  const sel: Selection = {
    selected,
    toggle: (key, on) => {
      const next = new Set(selected);
      if (on) next.add(key);
      else next.delete(key);
      setSelected(next);
    },
    setAll: (on) => setSelected(on ? new Set(rows.map(keyOf)) : NO_KEYS),
  };
  const selectedRows = rows.filter((r) => selected.has(keyOf(r)));

  return (
    <>
      <header className="flex flex-wrap items-end justify-between gap-3">
        <div className="flex flex-col gap-1">
          <h1 className="m-0 text-[22px] font-semibold tracking-[-.01em]">Listings</h1>
          <span className="text-[13px] text-muted-foreground">What is on Cardmarket and CardTrader: your price against the market, and what the next sync publishes.</span>
        </div>
        <div className="flex flex-wrap items-center gap-2 [&_form]:m-0">
          <SearchBox id="q" label="Search listings" placeholder="Search name or set code"
            className="min-h-[38px] max-w-[560px] flex-[1_1_320px] bg-surface-2 text-[13px]" {...searchBox} />
        </div>
      </header>

      <Kpis data={query.data} market={market} />

      <nav className="-mt-2 flex flex-wrap gap-1 border-b border-line" aria-label="Filter by status">
        {TABS.map(([value, label]) => (
          <PlainLink key={value || "all"} from={FROM} to="."
            search={withFilter<SaleSearch>(tabSearch(value))(search)}
            current={active === value ? "true" : false} className={tabClass(active === value)}>
            {label}
          </PlainLink>
        ))}
      </nav>

      {me.data && <SyncBanner market={cardtrader} />}

      <section aria-label="Cards for sale" className="flex flex-col gap-2">
        {selectedRows.length > 0 && <BulkBar game={game} rows={selectedRows} onDone={() => setSelected(NO_KEYS)} />}
        <div className="overflow-auto rounded-lg border border-line bg-card">
          <DataTable className="min-w-[860px]" framed={false} columns={columns(open, rows, sel, sets)} data={rows}
            getRowId={keyOf} empty={empty} extraChips={extraChips} />
        </div>
        <div className="px-0.5">
          <TableFoot>
            <span>Showing {intcomma(rows.length)} listing{pluralize(rows.length)}</span>
            {synced.length > 0 && (
              <span>{synced.map((m) => `Last ${m.name} sync ${naturaltime(m.last_sync)}`).join(" · ")}</span>
            )}
          </TableFoot>
        </div>
      </section>
      <ListingDialog />
    </>
  );
}
