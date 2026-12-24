import { useQuery } from "@tanstack/react-query";
import type { ColumnDef } from "@tanstack/react-table";
import { useState, type FormEvent, type MouseEvent, type ReactNode } from "react";
import { getRouteApi } from "@tanstack/react-router";
import { PlainLink } from "@/router/PlainLink";
import { collectionSearch, CONDITIONS, LANGUAGES, type CollectionSearch } from "@/router/schemas";
import { parseSearch, stringifySearch, toParams, withFilter } from "@/router/search";
import { parseList } from "@/table/params";
import { useSearchBox } from "@/table/useSearchBox";
import { hasColumnFilters } from "@/table/useTableSearch";
import { fieldErrors, useAction } from "../actions";
import {
  bulkUpdate, createView, deleteView, exportUrl, getCollection, getViews, updateView,
  type BulkFields, type Collection, type CollectionRow, type InventoryView, type SavedView,
} from "../api/collection";
import { getLocations } from "../api/locations";
import type { ListingStatus, Market } from "../api/sale";
import DataTable, { TableFoot, type FilterSpec } from "../components/DataTable";
import type { ExtraChip } from "../components/table/ActiveFilters";
import { Errors } from "../components/Field";
import { Filters } from "../components/Filters";
import FoilTag from "../components/FoilTag";
import MarketBadge, { marketName } from "../components/MarketBadge";
import type { MarketReading } from "../components/MarketPrices";
import { DownloadIcon, PlusIcon, ScanIcon, UploadIcon } from "../components/icons";
import SearchBox from "../components/SearchBox";
import StatusPill, { tabClass, type Tone as PillTone } from "../components/StatusPill";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { ALL, Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { BUTTON_GROUP, NUM } from "@/lib/styles";
import { cn } from "@/lib/utils";
import RetiredBadge from "../components/RetiredBadge";
import PageState from "../components/PageState";
import Pager from "../components/Pager";
import { categoryLabel, euro, intcomma, pluralize } from "../format";
import { useDocumentTitle } from "../hooks/useDocumentTitle";
import { useGame } from "../game";
import { DIALOG_STATE, useDialogParam } from "../hooks/useDialogParam";
import CardPreview from "../components/CardPreview";
import { ScanStartDialog } from "../screens/StartScreen";
import { IMPORT_PARAM, ImportDialog } from "./ImportPage";
import ItemDialog, { LOCATIONS_KEY } from "./ItemDialog";
import ListingDialog from "./ListingDialog";
import { MARKETS } from "./MarketFilter";
import { listingOn, MarketChecks } from "./RepriceDialog";

/** A euro amount with cents, or a dash for none. */
const money = (value: string | null) => (value === null ? "—" : euro(value, 2));

/** A signed percentage with a typographic minus: "+3.4%", "−5.2%", "0.0%". */
function signed(pct: number, digits: number) {
  const text = Math.abs(pct).toFixed(digits);
  const sign = Number(text) === 0 ? "" : pct > 0 ? "+" : "−";
  return `${sign}${text}%`;
}

type Tone = "danger" | "ok" | "warn" | undefined;

/** A listing's price against its market's price: the percentage, and its tone (danger under it, ok above it, as the
 * server's below_market); null when either is missing. */
export function vsMarket(price: string | null, market: string | null): { text: string; tone: Tone } | null {
  if (price === null || market === null || Number(market) <= 0) return null;
  const pct = ((Number(price) - Number(market)) / Number(market)) * 100;
  return { text: signed(pct, 1), tone: pct < 0 ? "danger" : pct > 0 ? "ok" : undefined };
}

/** One market of a row: its active listing's price, the market price read there, and the gap between the two. */
export type MarketLine = {
  market: Market;
  price: string | null;
  reading: MarketReading | null;
  delta: ReturnType<typeof vsMarket>;
};

/** The row's markets (listed on, or read on), in the markets' order: each listing is compared with its own market's
 * price, never with another market's. */
export function marketLines(r: Pick<CollectionRow, "listings" | "market">): MarketLine[] {
  return MARKETS.flatMap((m) => {
    const listing = listingOn(r, m);
    const reading = r.market.find((x) => x.market === m) ?? null;
    if (!listing && !reading) return [];
    const price = listing?.price ?? null;
    return [{ market: m, price, reading, delta: vsMarket(price, reading?.price ?? null) }];
  });
}

/** A percentage the server computed ("-10.0", "50"), signed as shown, with its tone (danger under 0, ok over it). */
function serverPct(value: string, digits: number): { text: string; tone: Tone } {
  const pct = Number(value);
  return { text: signed(pct, digits), tone: pct < 0 ? "danger" : pct > 0 ? "ok" : undefined };
}

/** Days since the item was added: "12d". */
export function age(addedAt: string, now = Date.now()) {
  return `${Math.max(0, Math.floor((now - new Date(addedAt).getTime()) / 86_400_000))}d`;
}

const TONE_TEXT = { danger: "text-danger", ok: "text-ok", warn: "text-warn" } as const;

/** The pill of each listing status (sold is not on sale: never shown). */
const STATUS_STATES: Record<Exclude<ListingStatus, "sold">, { label: string; tone: PillTone }> = {
  published: { label: "Live", tone: "ok" },
  to_publish: { label: "To publish", tone: "warn" },
  paused: { label: "Paused", tone: "off" },
  error: { label: "Error", tone: "bad" },
};

/** One market's listing of a row, as the Listing column shows it. */
export type ListingState = { market: Market; label: string; tone: PillTone };

/** The row's listings, one per market it is on (in the markets' order): Live, Paused, To publish, Error, or Underpriced
 * when an active listing is priced under its own market's price (the Listings' Underpriced tab, as the server's
 * below_market); none when it is not listed. */
export function listingStates(r: Pick<CollectionRow, "listings" | "market">): ListingState[] {
  return marketLines(r).flatMap((line) => {
    const listing = listingOn(r, line.market);
    if (!listing || listing.status === "sold") return [];
    const under = listing.status !== "error" && line.delta?.tone === "danger";
    return [{ market: line.market, ...(under ? { label: "Underpriced", tone: "warn" as const } : STATUS_STATES[listing.status]) }];
  });
}

/** The condition as a small outlined code, its name on hover; a dash for products. */
const Cond = ({ row: r }: { row: CollectionRow }) =>
  r.kind === "sealed" ? <>—</> : (
    <abbr title={r.condition_label} className="rounded-sm border border-line-2 px-1.5 py-px text-[11.5px] font-semibold text-foreground no-underline">
      {r.condition}
    </abbr>
  );

const route = getRouteApi("/_app/$game/inventory");
/** Where the page's links start from: `to="."` is the Inventory with another query. */
const FROM = "/$game/inventory";

/**
 * The page's query, as the route validated it; parsed again only to put the keys in the schema's order (the order of
 * the API's query string), as the route keeps the URL's.
 */
const useCollectionSearch = () => collectionSearch.parse(route.useSearch());

/** The query as the URL has it: the default view is left out. */
const inUrl = (search: CollectionSearch) => ({ ...search, view: search.view === "all" ? undefined : search.view });

/** The list's query: the dialogs' params don't change what the server is asked. */
function listParams(search: CollectionSearch) {
  return toParams({ ...inUrl(search), edit: undefined, sell: undefined, [IMPORT_PARAM]: undefined });
}

/** The list a query shows, in a stable form: no page, no dialog. */
function listOf(search: CollectionSearch) {
  const { page: _page, edit: _edit, sell: _sell, import: _import, ...list } = collectionSearch.parse(search);
  return stringifySearch(list);
}

/** Whether a saved view's query (as the server keeps it) is the list on screen; params unknown to the page don't count. */
export function sameView(viewQuery: string, current: CollectionSearch): boolean {
  return listOf(collectionSearch.parse(parseSearch(viewQuery))) === listOf(current);
}

/** A query string in a stable form (keys sorted, no page): what a saved view keeps. */
export function viewQuery(params: URLSearchParams | string) {
  const query = new URLSearchParams(params);
  query.delete("page");
  query.sort();
  return query.toString();
}

/** The views of the inventory, in the order of the tabs. */
const VIEWS: [Exclude<InventoryView, "below_market">, string][] = [
  ["all", "All stock"],
  ["not_listed", "Not listed"],
  ["stale", "Stale > 90 days"],
  ["bulk", "Bulk (< €0.50)"],
];

const NO_IDS: ReadonlySet<number> = new Set();

/** A plain click opens the modal; ctrl/cmd/shift/middle click keeps the link's own behaviour (/scan/ as a page). */
function openUnlessNewTab(e: MouseEvent, open: () => void) {
  if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
  e.preventDefault();
  open();
}

/** ledger/collection.html, as the "Inventory" of the new design (Main, MobileInventory, EmptyInventory). */
export default function CollectionPage() {
  useDocumentTitle("Inventory");
  const game = useGame();
  const params = useCollectionSearch();
  const navigate = route.useNavigate();
  const importDialog = useDialogParam(IMPORT_PARAM);
  // The previous page stays on screen while the next loads, so the search box keeps focus while typing.
  const list = listParams(params);
  const listKey = list.toString();
  const query = useQuery({
    queryKey: ["collection", game, listKey], queryFn: () => getCollection(game, list),
    // Only the same game's rows stay on screen while the next page loads.
    placeholderData: (prev, prevQuery) => (prevQuery?.queryKey[1] === game ? prev : undefined),
  });
  // Optional extras: without them the page has no saved views and the Location column offers only the locations selected.
  const savedViews = useQuery({ queryKey: ["collection-views", game], queryFn: () => getViews(game) });
  const locations = useQuery({ queryKey: LOCATIONS_KEY, queryFn: () => getLocations() });
  const q = params.q ?? "";
  const box = useSearchBox(q);
  // The selected rows belong to one list (game, filters, view, page): another list starts with none.
  const [selection, setSelection] = useState<{ key: string; ids: ReadonlySet<number> }>({ key: "", ids: NO_IDS });
  const selectedKey = `${game}|${listKey}`;
  const selected = selection.key === selectedKey ? selection.ids : NO_IDS;
  const setSelected = (ids: ReadonlySet<number>) => setSelection({ key: selectedKey, ids });
  const [scanOpen, setScanOpen] = useState(false);
  const kind = params.kind ?? "";
  const category = params.category ?? "";
  /** Changes filters (null clears one) and goes back to the first page. */
  const filter = (changes: Partial<Record<keyof CollectionSearch, string | null>>) =>
    void navigate({
      to: ".",
      search: withFilter<CollectionSearch>(
        Object.fromEntries(Object.entries(changes).map(([k, v]) => [k, v ?? undefined])) as Partial<CollectionSearch>,
      )(params),
    });

  if (!query.data) return <PageState error={query.error} />;
  const data = query.data;

  const openImport = importDialog.open(1);
  const openScan = (e: MouseEvent) => openUnlessNewTab(e, () => setScanOpen(true));
  const dialogs = (
    <>
      <ItemDialog />
      <ListingDialog />
      <ImportDialog />
      <ScanStartDialog game={game} open={scanOpen} onOpenChange={setScanOpen} />
    </>
  );

  const importLink = (
    <Button asChild className="min-h-[38px] px-3.5 text-[13px]">
      <PlainLink from={FROM} to="." search={openImport} state={DIALOG_STATE} resetScroll={false}><UploadIcon />Import CSV</PlainLink>
    </Button>
  );
  const addLink = (
    <Button asChild variant="primary" className="min-h-[38px] px-4 text-[13px]">
      <PlainLink to="/$game/catalog" params={{ game }} title="Add stock from the catalog"><PlusIcon />Add stock</PlainLink>
    </Button>
  );
  const title = (subtitle: string) => (
    <div className="flex flex-col gap-1">
      <h1 className="m-0 text-[22px] font-semibold tracking-[-.01em]">Inventory</h1>
      <span className="text-[13px] text-muted-foreground">{subtitle}</span>
    </div>
  );

  // No stock at all (no filter, no view): the onboarding instead of an empty table.
  if (!data.filtered && data.view === "all" && data.count === 0) {
    return (
      <>
        <header className="flex flex-wrap items-end justify-between gap-3">
          {title("Every copy you hold: what it cost, where it is, whether it is on sale.")}
          <div className="flex flex-wrap gap-2">
            {importLink}
            {addLink}
          </div>
        </header>
        <EmptyInventory game={game} openImport={openImport} onScan={openScan} />
        {dialogs}
      </>
    );
  }

  // The view is no filter: a view with nothing in it says so. (A search counts as a filter.)
  const { view: _view, ...rest } = Object.fromEntries(list);
  const empty = data.view !== "all" && !hasColumnFilters(rest) ? "No cards in this view." : "No cards match these filters.";

  const searchBox = (
    <SearchBox id="q" label="Search inventory" placeholder="Search name or set code"
      className={cn(
        "bg-surface-2 text-[13px]",
        "min-h-[38px] max-w-[560px] flex-[1_1_320px]",
      )}
      {...box} />
  );

  const filters = (
    <Filters>
      <ChipSelect id="f-kind" label="Type" allLabel="All types" value={kind}
        options={[["card", "Cards"], ["sealed", "Sealed"]]} onChange={(v) => filter({ kind: v })} />
      <ChipSelect id="f-category" label="Category" allLabel="All categories" value={category}
        options={data.categories.map((c) => [c, categoryLabel(c)])} onChange={(v) => filter({ category: v })} />
    </Filters>
  );

  /** A column's filter options: the values offered plus the ones selected (a legacy link's location). */
  const options = (offered: string[], selected: string[]) =>
    [...new Set([...offered, ...selected])].map((value) => ({ value, label: value }));
  const columnOptions: ColumnOptions = {
    // Set codes are upper-case: a legacy link's `?set=m21` is the option M21, not another one.
    sets: options(data.sets, parseList(params.set).map((s) => s.toUpperCase())),
    locations: options((locations.data?.results ?? []).map((l) => l.code), parseList(params.location)),
  };
  // The toolbar's filters as chips too, so the table's "Clear all" clears every filter (not the view).
  const extraChips: ExtraChip[] = [
    ...(kind ? [{ label: `Type: ${kind === "sealed" ? "Sealed" : "Cards"}`, clear: { kind: undefined } }] : []),
    ...(category ? [{ label: `Category: ${categoryLabel(category)}`, clear: { category: undefined } }] : []),
    ...(q ? [{ label: `Search: ${q}`, clear: { q: undefined } }] : []),
  ];

  const selectedRows = data.results.filter((r) => selected.has(r.id));
  const bulkBar = selected.size > 0 && (
    <BulkBar game={game} rows={selectedRows} onDone={() => setSelected(NO_IDS)} />
  );

  return (
    <>
      <div className="flex flex-wrap items-center gap-3 border-b border-line pb-4">
        {searchBox}
        <div className="ml-auto flex flex-wrap gap-2">
          {importLink}
          <Button asChild className="min-h-[38px] px-3.5 text-[13px]">
            <PlainLink to="/$game/scan" params={{ game }} onClick={openScan}><ScanIcon size={16} />Scan batch</PlainLink>
          </Button>
          {addLink}
        </div>
      </div>
      <header className="-mt-2 flex flex-wrap items-end justify-between gap-3">
        {title("Every copy you hold: what it cost, where it is, whether it is on sale.")}
        <div className="flex flex-wrap gap-2">
          <Button asChild size="sm" className="min-h-[34px] text-[12.5px]">
            <a href={exportUrl(game)}><DownloadIcon />Export</a>
          </Button>
        </div>
      </header>

      <Kpis stats={data.stats} />

      {/* The server's view, or the one asked when the server fell back to all. */}
      <Views current={data.view === "all" || data.view === "below_market" ? params.view : data.view} counts={data.views}
        saved={savedViews.data?.results ?? []} search={params} query={viewQuery(list)} game={game} />

      {filters}

      <section aria-label="Cards" className="flex flex-col gap-1 -mt-3">
        <div className="overflow-hidden rounded-[8px] border border-line bg-card">
          {bulkBar}
          <InventoryTable rows={data.results} empty={empty} selected={selected} onSelect={setSelected}
            options={columnOptions} extraChips={extraChips} />
        </div>
        <div className="px-0.5 py-2">
          <TableFoot>
            <span>{showing(data)}</span>
            <Pager page={data.page} numPages={data.num_pages} />
          </TableFoot>
        </div>
      </section>
      {dialogs}
    </>
  );
}

/** "Showing 51–100 of 1,240 SKUs": the page's rows (a SKU is one stack: card, condition, language, finish). */
export function showing({ results, count, page, num_pages: pages }: Pick<Collection, "results" | "count" | "page" | "num_pages">) {
  if (results.length === 0) return `Showing 0 of ${intcomma(count)} SKUs`;
  // Every page but the last is full: the last one ends at the count.
  const first = page < pages ? (page - 1) * results.length + 1 : count - results.length + 1;
  return `Showing ${intcomma(first)}–${intcomma(first + results.length - 1)} of ${intcomma(count)} SKUs`;
}

/** EmptyInventory: no stock yet, the ways to bring it in. */
function EmptyInventory({ game, openImport, onScan }: {
  game: string; openImport: (prev: CollectionSearch) => CollectionSearch; onScan: (e: MouseEvent) => void;
}) {
  const way = "flex flex-col gap-1.5 rounded-[10px] border p-4 text-left text-foreground no-underline hover:border-primary";
  const body = (title: string, sub: string, cta: string) => (
    <>
      <span className="text-[14.5px] font-semibold">{title}</span>
      <span className="text-[13px] leading-[1.45] text-muted-foreground">{sub}</span>
      <span className="mt-1 text-[13px] font-medium text-brand">{cta}</span>
    </>
  );
  return (
    <section aria-labelledby="empty-title" className="flex flex-col items-center gap-3.5 rounded-[12px] border border-line bg-card px-6 py-12 text-center">
      <span aria-hidden="true" className="flex size-14 items-center justify-center rounded-[14px] bg-brand-bg text-brand">
        <svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8">
          <rect x="3" y="7" width="13" height="14" rx="2" /><path d="M8 3h11a2 2 0 0 1 2 2v12" />
        </svg>
      </span>
      <h2 id="empty-title" className="m-0 text-xl font-semibold">No stock yet</h2>
      <p className="m-0 max-w-[460px] text-sm leading-normal text-muted-foreground">
        Bring in what you already sell. CardLedger matches every copy to the catalog, prices it against the market
        and keeps quantities in sync with Cardmarket and CardTrader.
      </p>
      <div className="mt-2.5 grid w-full max-w-[840px] gap-3 grid-cols-3">
        <PlainLink from={FROM} to="." search={openImport} state={DIALOG_STATE} resetScroll={false}
          className={cn(way, "border-primary bg-brand-bg")}>
          {body("Upload a CSV", "From another tool or a spreadsheet: one row per card, its columns matched to your stock.", "Choose a file")}
        </PlainLink>
        <PlainLink to="/$game/scan" params={{ game }} onClick={onScan} className={cn(way, "border-line bg-card")}>
          {body("Scan with your webcam", "For a new collection. Hold each card up to the camera, pick the condition, done.", "Open the scanner")}
        </PlainLink>
        <PlainLink to="/$game/catalog" params={{ game }} className={cn(way, "border-line bg-card")}>
          {body("Add from the catalog", "Search any card or sealed product and add its copies by hand.", "Open the catalog")}
        </PlainLink>
      </div>
    </section>
  );
}

/** The KPI strip: one bordered box split in cells. The stock as a warehouse: the prices on the markets are the Listings'. */
function Kpis({ stats }: { stats: Collection["stats"] }) {
  const listed = stats.total ? `${((stats.for_sale / stats.total) * 100).toFixed(1)}%` : "—";
  return (
    <section
      aria-label="Summary"
      className="grid grid-cols-[repeat(auto-fit,minmax(170px,1fr))] gap-0 overflow-hidden rounded-lg border border-line bg-card"
    >
      <Kpi label="Stock at cost" value={stats.cost_value === null ? "—" : euro(stats.cost_value, 0)} sub="what you paid for it" />
      <Kpi label="Copies" value={intcomma(stats.total)} sub={`${intcomma(stats.unique)} unique`} />
      <Kpi label="On sale" value={listed} sub={`${intcomma(stats.not_listed)} not listed`} />
      <Kpi label="Stale > 90 days" value={intcomma(stats.stale)} sub="in stock for over 90 days" tone={stats.stale ? "warn" : undefined} />
    </section>
  );
}

function Kpi({ label, value, sub, tone }: { label: string; value: string; sub: string; tone?: "danger" | "ok" | "warn" }) {
  return (
    <div
      data-tone={tone}
      className="flex min-w-0 flex-col gap-1 border-r border-line bg-card px-4 py-3.5 last:border-r-0"
    >
      <span className="text-muted-foreground text-[11px] font-semibold tracking-[.05em] uppercase">{label}</span>
      <span className="truncate font-mono font-medium tabular-nums text-xl">{value}</span>
      <span className={cn("leading-[1.35] text-xs", tone ? TONE_TEXT[tone] : "text-muted-foreground")}>{sub}</span>
    </div>
  );
}

type ViewsProps = {
  current: CollectionSearch["view"]; counts: Collection["views"];
  game: string;
  /** The user's saved views, tabs after the built-in ones. */
  saved: SavedView[];
  /** The query on screen: the saved view it shows is current. */
  search: CollectionSearch;
  /** The list's query in viewQuery's form: what "+ Save view" saves. */
  query: string;
};

/** "Show": the views of the stock (`?view=`) with their counts. Underlined tabs. */
function Views({ current, counts, game, saved, search, query }: ViewsProps) {
  const [dialog, setDialog] = useState<"new" | SavedView | null>(null);
  const savedCurrent = saved.find((v) => sameView(v.query, search));
  return (
    <div className="flex flex-col gap-1.5 -mt-2">
      <span id="views-label" className="text-xs font-medium text-muted-foreground sr-only">Show</span>
      <nav aria-labelledby="views-label" className="flex flex-wrap gap-1 border-b border-line">
        {VIEWS.map(([view, label]) => (
          <PlainLink from={FROM} key={view} to="." search={withFilter<CollectionSearch>({ view })(search)}
            current={view === current && !savedCurrent}
            className={cn(tabClass(view === current), "flex items-center gap-1")}>
            <span className="min-w-0 truncate flex-none">{label}</span>
            <span className="flex-none font-mono text-muted-foreground tabular-nums ml-1 text-[11px] font-normal">
              {intcomma(counts[view])}
            </span>
          </PlainLink>
        ))}
        {saved.map((v) => {
          const on = v === savedCurrent;
          return (
            <span key={v.id} className="flex items-center">
              <PlainLink from={FROM} to="." search={collectionSearch.parse(parseSearch(v.query))} current={on}
                data-saved="true" className={cn(tabClass(on), "flex items-center gap-1", on && "pr-1")}>
                <span className="min-w-0 truncate flex-none">{v.name}</span>
              </PlainLink>
              {on && (
                <button type="button" aria-label={`Edit view ${v.name}`} title="Rename or delete this view"
                  className="flex size-6 cursor-pointer items-center justify-center rounded-sm border-0 bg-transparent text-muted-foreground hover:bg-accent hover:text-foreground"
                  onClick={() => setDialog(v)}>
                  <svg width="14" height="14" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
                    <circle cx="5" cy="12" r="1.8" /><circle cx="12" cy="12" r="1.8" /><circle cx="19" cy="12" r="1.8" />
                  </svg>
                </button>
              )}
            </span>
          );
        })}
        {!savedCurrent && (
          <button type="button" onClick={() => setDialog("new")}
            className="cursor-pointer border-0 bg-transparent px-2 py-2 text-[13px] text-brand hover:underline">
            + Save view
          </button>
        )}
      </nav>
      <ViewDialog key={dialog === null ? "" : dialog === "new" ? "new" : dialog.id} game={game} query={query}
        view={dialog} close={() => setDialog(null)} />
    </div>
  );
}

/** "+ Save view" (a name for the list on screen) or, for a saved view, its name to change and a Delete button. */
function ViewDialog({ game, query, view, close }: { game: string; query: string; view: "new" | SavedView | null; close: () => void }) {
  const editing = view !== null && view !== "new" ? view : null;
  const [name, setName] = useState(editing?.name ?? "");
  const save = useAction((n: string) => (editing ? updateView(editing.id, { name: n }) : createView(game, { name: n, query })),
    { navigates: true });
  const remove = useAction(() => deleteView(editing!.id), { navigates: true });
  const errors = fieldErrors(save.error, "name") ?? fieldErrors(save.error, "query");
  function submit(e: FormEvent) {
    e.preventDefault();
    if (name.trim()) save.mutate(name.trim(), { onSuccess: close });
  }
  function confirmRemove() {
    if (editing && window.confirm(`Delete the view "${editing.name}"?`)) remove.mutate(undefined, { onSuccess: close });
  }
  return (
    <Dialog open={view !== null} onOpenChange={(o) => !o && close()}>
      {view !== null && (
        <DialogContent title={editing ? "Edit view" : "Save view"}
          description={editing ? "Rename this saved view or delete it." : "Save these filters, view and search as a tab of the inventory."}>
          <form className="flex flex-col gap-5" onSubmit={submit}>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="view-name">Name</Label>
              <Input id="view-name" autoFocus required maxLength={60} placeholder="e.g. NM foils to list" value={name}
                onChange={(e) => setName(e.target.value)} />
              <Errors errors={errors} />
            </div>
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div className={BUTTON_GROUP}>
                <Button type="submit" variant="primary" disabled={save.isPending}>{editing ? "Rename" : "Save view"}</Button>
                <Button type="button" variant="ghost" onClick={close}>Cancel</Button>
              </div>
              {editing && (
                <Button type="button" variant="danger" disabled={remove.isPending} onClick={confirmRemove}>Delete view</Button>
              )}
            </div>
          </form>
        </DialogContent>
      )}
    </Dialog>
  );
}

/** The Listing cell: a market tag and the state of each listing (Not listed when none); a link to the listing dialog
 * (`?sell=`). The prices against the market are the Listings' page. */
function ListingLink({ row: r }: { row: CollectionRow }) {
  const sell = useDialogParam("sell");
  const states = listingStates(r);
  return (
    <PlainLink from={FROM} to="." search={sell.open(r.id)} state={DIALOG_STATE} resetScroll={false} title={`Listing of ${r.name}`}
      className="inline-flex items-center gap-2.5 text-xs whitespace-nowrap text-foreground no-underline hover:text-brand">
      {states.length === 0 ? <StatusPill tone="off">Not listed</StatusPill> : states.map((s) => (
        <span key={s.market} data-market={s.market} className="inline-flex items-center gap-1">
          <MarketBadge market={s.market} />
          <StatusPill tone={s.tone}><span className="sr-only">{marketName(s.market)}: </span>{s.label}</StatusPill>
        </span>
      ))}
    </PlainLink>
  );
}

type Option = { value: string; label: string };

/** The options of the columns' filters that come from the data: sets, locations. */
type ColumnOptions = { sets: Option[]; locations: Option[] };

type TableProps = {
  rows: CollectionRow[];
  empty: ReactNode;
  selected: ReadonlySet<number>;
  onSelect: (ids: ReadonlySet<number>) => void;
  options: ColumnOptions;
  extraChips?: ExtraChip[];
};

const codes = (values: readonly string[]): Option[] => values.map((value) => ({ value, label: value }));
const FOIL_OPTIONS: Option[] = [{ value: "1", label: "Foil" }, { value: "0", label: "Non-foil" }];
const range = (param: string, label: string): FilterSpec[] => [{ kind: "range", param, label }];
const RIGHT = { align: "right" } as const;
const MONO = "font-mono text-xs whitespace-nowrap text-text-3";

/** The inventory table: a checkbox per row (and one for the whole page), the copies, cost, margin and listing. The card's
 * name opens its copies (`?edit=`), the listing cell its listing (`?sell=`). Each header sorts and filters the list. */
function InventoryTable({ rows, empty, selected, onSelect, options, extraChips }: TableProps) {
  const edit = useDialogParam("edit");
  const search = useCollectionSearch();
  const all = rows.length > 0 && rows.every((r) => selected.has(r.id));
  const some = rows.some((r) => selected.has(r.id));
  function toggle(id: number, on: boolean) {
    const next = new Set(selected);
    if (on) next.add(id);
    else next.delete(id);
    onSelect(next);
  }
  const columns: ColumnDef<CollectionRow>[] = [
    {
      id: "select", meta: { className: "w-8" },
      header: () => (
        <Checkbox aria-label="Select all on this page" disabled={rows.length === 0}
          checked={all ? true : some ? "indeterminate" : false}
          onCheckedChange={(c) => onSelect(c === true ? new Set(rows.map((r) => r.id)) : NO_IDS)} />
      ),
      cell: ({ row: { original: r } }) => (
        <Checkbox aria-label={`Select ${r.name}`} checked={selected.has(r.id)} onCheckedChange={(c) => toggle(r.id, c === true)} />
      ),
    },
    {
      id: "card", header: "Card",
      meta: { sort: "name", filters: [
        { kind: "enum", param: "set", label: "Set", options: options.sets, ignoreCase: true },
        { kind: "enum", param: "foil", label: "Foil", options: FOIL_OPTIONS },
      ] },
      cell: ({ row: { original: r } }) => (
        <div className="flex w-fit items-center gap-2.5">
          {r.image_url ? (
            <CardPreview image={r.image_url} large={r.image_large_url} name={r.name} />
          ) : (
            <span aria-hidden="true" className="h-9 w-[26px] flex-none rounded-[3px] bg-muted" />
          )}
          <div className="flex min-w-0 flex-col">
            <span className="font-medium whitespace-nowrap">
              <PlainLink from={FROM} to="." search={edit.open(r.id)} state={DIALOG_STATE} resetScroll={false} title="Edit the copies"
                className="text-foreground no-underline hover:text-brand hover:underline">{r.name}</PlainLink>
              {r.foil && <FoilTag />}
              <RetiredBadge inCatalog={r.in_catalog} className="ml-1.5" />
            </span>
            <span className="text-[11.5px] whitespace-nowrap text-muted-foreground">
              <span className="font-mono">{r.set_code}</span>
              {r.kind === "sealed" && r.category && <> · {categoryLabel(r.category)}</>}
              {r.variant && <> · {r.variant}</>}
            </span>
          </div>
        </div>
      ),
    },
    {
      id: "cond", header: "Cond.",
      meta: { sort: "cond", filters: [{ kind: "enum", param: "cond", label: "Condition", options: codes(CONDITIONS) }], className: "text-text-2" },
      cell: ({ row: { original: r } }) => <Cond row={r} />,
    },
    {
      id: "lang", header: "Lang", accessorKey: "language",
      meta: { sort: "lang", filters: [{ kind: "enum", param: "lang", label: "Language", options: codes(LANGUAGES) }], className: "text-muted-foreground" },
    },
    {
      id: "location", header: "Location",
      meta: { sort: "location", filters: [{ kind: "enum", param: "location", label: "Location", options: options.locations }], className: MONO },
      cell: ({ row: { original: r } }) => r.location || "—",
    },
    {
      id: "lot", header: "Lot",
      // A lot code typed (exact, any case: the API's iexact), not options from the rows on screen.
      meta: { sort: "lot", filters: [{ kind: "text", param: "lot", label: "Lot" }], className: MONO },
      cell: ({ row: { original: r } }) => r.lot ? (
        <PlainLink from={FROM} to="." search={withFilter<CollectionSearch>({ lot: r.lot })(search)} title={`Only lot ${r.lot}`}
          className="text-text-3 no-underline hover:text-brand hover:underline">{r.lot}</PlainLink>
      ) : "—",
    },
    {
      id: "qty", header: "Qty", accessorKey: "quantity",
      meta: { ...RIGHT, sort: "qty", filters: range("qty", "Qty"), className: NUM },
    },
    {
      id: "cost", header: "Cost",
      meta: { ...RIGHT, sort: "cost", filters: range("cost", "Cost"), className: cn(NUM, "text-muted-foreground") },
      cell: ({ row: { original: r } }) => money(r.cost),
    },
    {
      id: "margin", header: "Margin",
      meta: { ...RIGHT, sort: "margin", filters: range("margin", "Margin (%)"), className: NUM },
      cell: ({ row: { original: r } }) => (r.margin === null ? "—" : serverPct(r.margin, 0).text),
    },
    {
      id: "listing", header: "Listing", meta: { sort: "listing" },
      cell: ({ row: { original: r } }) => <ListingLink row={r} />,
    },
    {
      id: "age", header: "Age",
      // Ascending age is the newest first: `-added`.
      meta: { ...RIGHT, sort: "added", sortDescFirst: true, filters: [{ kind: "dates", param: "added", label: "Added" }],
        className: cn(NUM, "text-muted-foreground") },
      cell: ({ row: { original: r } }) => age(r.added_at),
    },
  ];
  return (
    <DataTable framed={false} className="min-w-[1000px] text-[13px]" columns={columns} data={rows} empty={empty}
      getRowId={(r) => String(r.id)} extraChips={extraChips}
      rowProps={(r) => {
        const on = selected.has(r.id);
        return {
          "data-selected": on ? "true" : undefined,
          className: cn(on && "bg-brand-bg shadow-[inset_3px_0_0_var(--color-primary)] [tbody_&]:hover:bg-brand-bg"),
        };
      }} />
  );
}

/** The dark bar over the table while rows are selected: what is selected and the bulk actions on it. */
function BulkBar({ game, rows, onDone }: { game: string; rows: CollectionRow[]; onDone: () => void }) {
  const [dialog, setDialog] = useState<"move" | "list" | null>(null);
  const run = useAction((data: BulkFields) => bulkUpdate(game, data));
  const ids = rows.map((r) => r.id);
  const copies = rows.reduce((n, r) => n + r.quantity, 0);
  const costed = rows.filter((r) => r.cost !== null);
  const atCost = costed.reduce((sum, r) => sum + Number(r.cost) * r.quantity, 0);

  function act(fields: Omit<BulkFields, "ids">) {
    run.mutate({ ids, ...fields }, { onSuccess: () => { setDialog(null); onDone(); } });
  }

  function confirmDelete() {
    if (window.confirm(`Delete ${ids.length} ${pluralize(ids.length, "item", "items")} from the collection?`)) act({ action: "delete" });
  }

  const btn = "min-h-8 rounded-[5px] border-bar-line bg-bar-btn px-3 text-[12.5px] font-normal text-white hover:border-bar-line hover:bg-bar-line hover:text-white";
  return (
    <div role="toolbar" aria-label="Bulk actions" className="flex flex-wrap items-center gap-3 bg-bar px-3 py-2 text-[13px] text-white">
      <span className="font-semibold">{ids.length} selected</span>
      <span className="text-side-muted">
        · {intcomma(copies)} {pluralize(copies, "copy", "copies")}
        {costed.length > 0 && <> · {euro(atCost.toFixed(2), 2)} at cost</>}
      </span>
      <div className="ml-auto flex flex-wrap gap-1.5">
        <Button variant="primary" size="sm" className="min-h-8 rounded-[5px] px-3 text-[12.5px]" disabled={run.isPending}
          onClick={() => setDialog("list")}>List on…</Button>
        <Button size="sm" className={btn} disabled={run.isPending} onClick={() => setDialog("move")}>Move location</Button>
        <Button size="sm" className={btn} disabled={run.isPending} onClick={confirmDelete}>Delete</Button>
      </div>
      <ListPrompt key={`list-${dialog}`} open={dialog === "list"} count={ids.length} pending={run.isPending} close={() => setDialog(null)}
        submit={(markets) => act({ action: "list", markets })} />
      <MovePrompt key={dialog ?? ""} open={dialog === "move"} count={ids.length} pending={run.isPending} close={() => setDialog(null)}
        submit={(value) => act({ action: "set_location", location: value.trim() })} />
    </div>
  );
}

/** "List on…": the markets to list the selected items on, at the price the repricing rules quote (unpriced when none
 * does: the next sync prices them from the market). */
function ListPrompt({ open, count, pending, close, submit }: {
  open: boolean; count: number; pending: boolean; close: () => void; submit: (markets: Market[]) => void;
}) {
  const [markets, setMarkets] = useState<Market[]>(["ct"]);
  return (
    <Dialog open={open} onOpenChange={(o) => !o && close()}>
      {open && (
        <DialogContent title="List on…"
          description={`List ${count} ${pluralize(count, "item", "items")} on the markets you choose, at the price your rules set, or priced at the next sync from the market.`}>
          <form className="flex flex-col gap-5" onSubmit={(e) => { e.preventDefault(); submit(markets); }}>
            <MarketChecks value={markets} onChange={setMarkets} />
            <div className={BUTTON_GROUP}>
              <Button type="submit" variant="primary" disabled={pending || markets.length === 0}>List</Button>
              <Button type="button" variant="ghost" onClick={close}>Cancel</Button>
            </div>
          </form>
        </DialogContent>
      )}
    </Dialog>
  );
}

/** The small dialog asking the location of "Move location". */
function MovePrompt({ open, count, pending, close, submit }: {
  open: boolean; count: number; pending: boolean; close: () => void; submit: (value: string) => void;
}) {
  const [value, setValue] = useState("");
  return (
    <Dialog open={open} onOpenChange={(o) => !o && close()}>
      {open && (
        <DialogContent title="Move location"
          description={`The storage location of ${count} ${pluralize(count, "item", "items")}; leave it blank to clear it.`}>
          <form className="flex flex-col gap-5" onSubmit={(e) => { e.preventDefault(); submit(value); }}>
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="bulk-value">Location</Label>
              <Input id="bulk-value" type="text" maxLength={40} className="font-mono" value={value} onChange={(e) => setValue(e.target.value)} />
            </div>
            <div className={BUTTON_GROUP}>
              <Button type="submit" variant="primary" disabled={pending}>Move</Button>
              <Button type="button" variant="ghost" onClick={close}>Cancel</Button>
            </div>
          </form>
        </DialogContent>
      )}
    </Dialog>
  );
}

type ChipSelectProps = {
  id: string;
  /** The filter's name, shown in the chip before the value ("Set Any"). */
  label: string;
  /** The item that clears the filter, e.g. "All sets". */
  allLabel: string;
  value: string;
  options: [value: string, label: string][];
  onChange: (value: string | null) => void;
};

/** A filter chip of the design: "Name Value ▾", blue when set; its first item clears the filter. */
function ChipSelect({ id, label, allLabel, value, options, onChange }: ChipSelectProps) {
  return (
    <>
      <label htmlFor={id} className="sr-only">{label}</label>
      <Select value={value} onValueChange={(v) => onChange(v === ALL ? null : v)}>
        <SelectTrigger
          id={id}
          size="sm"
          data-active={value ? "true" : undefined}
          className={cn(
            "w-fit gap-1.5 rounded-md bg-card px-2.5 text-[12.5px] text-foreground data-[placeholder]:text-foreground data-[size=sm]:min-h-8 hover:border-line-hover",
            value && "border-brand-line bg-brand-bg",
          )}
        >
          <span aria-hidden="true" className="text-muted-foreground">{label}</span>
          <span className="font-medium"><SelectValue placeholder="Any" /></span>
        </SelectTrigger>
        <SelectContent>
          <SelectItem value={ALL}>{allLabel}</SelectItem>
          {options.map(([v, l]) => (
            <SelectItem key={v} value={v}>{l}</SelectItem>
          ))}
        </SelectContent>
      </Select>
    </>
  );
}
