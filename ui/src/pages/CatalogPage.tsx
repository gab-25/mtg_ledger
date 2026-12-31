import { useQuery } from "@tanstack/react-query";
import type { ColumnDef } from "@tanstack/react-table";
import { useMemo, type MouseEvent } from "react";
import { getRouteApi } from "@tanstack/react-router";
import { PlainLink } from "@/router/PlainLink";
import { type CatalogSearch } from "@/router/schemas";
import { toParams } from "@/router/search";
import { parseList, parseOrdering } from "@/table/params";
import { useSearchBox } from "@/table/useSearchBox";
import { useTableSearch } from "@/table/useTableSearch";
import { getCategories, searchCatalog, type CatalogPage as Results, type Printing } from "../api/catalog";
import DataTable, { TableFoot, type FilterSpec } from "../components/DataTable";
import type { ExtraChip } from "../components/table/ActiveFilters";
import { FilterSelect } from "../components/Filters";
import { ClearIcon, PlusIcon } from "../components/icons";
import SearchBox from "../components/SearchBox";
import { Button, buttonVariants } from "@/components/ui/button";
import { NUM, HINT } from "@/lib/styles";
import { cn } from "@/lib/utils";
import RetiredBadge from "../components/RetiredBadge";
import PageState from "../components/PageState";
import Pager from "../components/Pager";
import { categoryLabel, dateLong, euro, intcomma } from "../format";
import CatalogUpdate from "../components/CatalogUpdate";
import AddFromCatalog from "./AddFromCatalog";
import CardPreview from "../components/CardPreview";
import { useDocumentTitle } from "../hooks/useDocumentTitle";

/** The orderings of the API, as the result line names them. */
const ORDERINGS: Record<string, string> = { name: "name", year: "year", stock: "stock", sold: "sold", price: "price" };

/** After an add the next search starts at once: focus on the search box, its text selected. */
function focusSearch() {
  const input = document.getElementById("q") as HTMLInputElement | null;
  input?.focus();
  input?.select();
}

/** "M21 · #1": the set code and collector number of a printing. */
const codeOf = (p: Printing) => `${p.expansion_code.toUpperCase()}${p.number ? ` · #${p.number}` : ""}`;

const route = getRouteApi("/_app/catalog");
/** Where the page's links start from: `to="."` is the Catalog with another query. */
const FROM = "/catalog";

/** The Printing column's filters: the set's code and the collector number (the API takes them as typed). */
const PRINTING_FILTERS: FilterSpec[] = [
  { kind: "text", param: "set", label: "Set" },
  { kind: "text", param: "number", label: "Number" },
];
const STOCK_FILTERS: FilterSpec[] = [
  { kind: "enum", param: "owned", label: "Owned", options: [{ value: "1", label: "Owned only" }] },
  { kind: "range", param: "stock", label: "In stock" },
];

const columns = (rarities: string[], open: (p: Printing) => CatalogSearch, onAdded: () => void): ColumnDef<Printing>[] => [
  {
    id: "printing", header: "Printing", meta: { sort: "name", filters: PRINTING_FILTERS },
    cell: ({ row: { original: p } }) => (
      <div className="flex items-center gap-2.5">
        {p.image_url ? (
          <CardPreview image={p.image_url} large={p.image_large_url} name={p.name} className="h-9 w-[26px]" />
        ) : (
          <span aria-hidden="true" className="h-9 w-[26px] flex-none rounded-[3px] bg-surface-2" />
        )}
        <div className="flex min-w-0 flex-col">
          <span className="text-[13px] font-medium whitespace-nowrap">
            <PlainLink from={FROM} to="." search={open(p)} replace className="text-foreground no-underline hover:text-brand">{p.name}</PlainLink>
            <RetiredBadge inCatalog={p.in_catalog} className="ml-1.5" />
          </span>
          <span className="text-[11.5px] text-muted-foreground" title={p.expansion_name}>
            {p.expansion_name} · {codeOf(p)}{p.variant && ` · ${p.variant}`}
          </span>
        </div>
      </div>
    ),
  },
  {
    // The API's year ordering is newest expansion first.
    id: "year", header: "Year",
    meta: { sort: "year", sortDescFirst: true, filters: [{ kind: "range", param: "year", label: "Year" }], className: "text-[12.5px] text-text-3" },
    cell: ({ row: { original: p } }) => p.year ?? "—",
  },
  {
    id: "rarity", header: "Rarity",
    meta: { filters: [{ kind: "enum", param: "rarity", label: "Rarity", options: rarities.map((value) => ({ value, label: value })) }], className: "text-[12.5px]" },
    cell: ({ row: { original: p } }) => p.rarity || "—",
  },
  {
    id: "stock", header: "In stock", meta: { sort: "stock", filters: STOCK_FILTERS, align: "right", className: cn(NUM, "text-[13px]") },
    cell: ({ row: { original: p } }) => (p.owned_qty !== null ? intcomma(p.owned_qty) : "—"),
  },
  {
    id: "sold", header: "Sold 30d",
    meta: { sort: "sold", filters: [{ kind: "range", param: "sold", label: "Sold 30d" }], align: "right", className: cn(NUM, "text-[13px] text-muted-foreground") },
    cell: ({ row: { original: p } }) => p.sold_30d ?? "—",
  },
  {
    id: "price", header: "Price",
    meta: { sort: "price", filters: [{ kind: "range", param: "price", label: "Price (€)" }], align: "right", className: cn(NUM, "text-[13px]") },
    cell: ({ row: { original: p } }) => (
      <div className="flex flex-col items-end">
        <span>{p.price_eur ? euro(p.price_eur, 2) : "—"}</span>
        {p.price_eur_foil && <span className="text-[11.5px] text-muted-foreground">foil {euro(p.price_eur_foil, 2)}</span>}
      </div>
    ),
  },
  {
    id: "add", header: () => <span className="sr-only">Add</span>, meta: { align: "right", className: "text-right" },
    cell: ({ row: { original: p } }) => <AddFromCatalog printing={p} onAdded={onAdded} />,
  },
];

/** The catalog: every printing of the catalog, cards and sealed products (formerly ledger/cards.html), with a detail of the selected one (`?p=`). */
export default function CatalogPage() {
  useDocumentTitle("Catalog");
  const search = route.useSearch();
  // The selected printing (`p`) is the aside's, not a filter: the API never gets it.
  const { p: _p, ...filters } = search;
  const params = toParams(filters);
  const paramsKey = params.toString();
  const navigate = route.useNavigate();
  const table = useTableSearch();
  // The previous results stay on screen while the next load, so the search box keeps focus while typing.
  const query = useQuery({
    queryKey: ["catalog", paramsKey], queryFn: () => searchCatalog(params),
    placeholderData: (prev) => prev,
  });
  const categories = useQuery({ queryKey: ["categories"], queryFn: () => getCategories() });
  const q = search.q ?? "";
  const searchBox = useSearchBox(q);
  const rarities = useMemo(
    () => [...new Set([...(query.data?.results ? (query.data.rarities ?? []) : []), ...parseList(search.rarity)])],
    [query.data, search.rarity],
  );

  if (!query.data) return <PageState error={query.error} />;
  const data = query.data;
  /** The rows shown: the search results, or before searching the latest releases (if the backend sends them). */
  const listed: Results | null = data.searched || data.results ? (data as Results) : null;
  const emptyCatalog = !data.searched && listed?.count === 0 && !search.set && !search.number
    && !search.kind && !search.category && !search.owned;
  const selected = listed?.results.find((p) => p.id === search.p) ?? null;

  /** The current search with another selected printing (null: none), keeping the page number. */
  const selectSearch = (p: Printing | null): CatalogSearch => ({ ...search, p: p?.id });
  const pageSearch = (page: number): CatalogSearch => ({ ...search, p: undefined, page });
  const select = (e: MouseEvent, p: Printing) => {
    // The image, the Add button and the name's link do their own thing.
    if ((e.target as HTMLElement).closest("a, button, [role=dialog]")) return;
    void navigate({ to: ".", search: selectSearch(p), replace: true });
  };
  // The toolbar's filters as chips too, so the table's "Clear all" clears every filter.
  const extraChips: ExtraChip[] = [
    ...(search.kind ? [{ label: `Type: ${search.kind === "sealed" ? "Sealed" : "Cards"}`, clear: { kind: undefined } }] : []),
    ...(search.category ? [{ label: `Category: ${categoryLabel(search.category)}`, clear: { category: undefined } }] : []),
    ...(q ? [{ label: `Search: ${q}`, clear: { q: undefined } }] : []),
  ];
  const sortedBy = ORDERINGS[parseOrdering(search.ordering)?.key ?? ""];

  return (
    <>
      <header className="flex flex-wrap items-end justify-between gap-3">
        <div className="flex flex-col gap-1">
          <h1 className="m-0 text-[22px] font-semibold tracking-[-.01em]">Catalog</h1>
          <span className="text-[13px] text-muted-foreground">
            Every printing in the catalog, with what you already hold.
          </span>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {/* There is no blank "add stock" dialog yet: adding starts from a printing, found with the search. */}
          <Button type="button" variant="primary" className="min-h-[38px] text-[13px]" onClick={focusSearch}
            title="Find the printing to add, then use its Add button">
            <PlusIcon />Add to stock
          </Button>
        </div>
      </header>

      <div className="flex gap-2 flex-row flex-wrap items-center">
        <SearchBox id="q" label="Search the catalog" placeholder="Search by name or set code…" autoFocus
          className="max-w-[520px] min-h-[38px] flex-[1_1_360px] bg-card" {...searchBox} />
        <CatalogUpdate />
        <FilterSelect id="f-kind" label="Type" placeholder="Type" allLabel="All types" value={search.kind ?? ""}
          options={[["card", "Cards"], ["sealed", "Sealed"]]} onChange={(v) => table.update({ kind: v || undefined })} />
        <FilterSelect id="f-category" label="Category" placeholder="Category" allLabel="All categories"
          value={search.category ?? ""} options={(categories.data ?? []).map((c) => [c, categoryLabel(c)])}
          onChange={(v) => table.update({ category: v || undefined })} />
      </div>

      {emptyCatalog && <PageState empty="The catalog is empty: press Update catalog to download it." />}

      {!data.searched && !listed && !emptyCatalog && (
        <p className={cn("m-0", HINT)}>
          Search the catalog — every printing, cards and sealed products — by
          name, set code or collector number, or list what you own.
        </p>
      )}

      {listed && !emptyCatalog && (
        <div className="flex items-start gap-4 max-[899px]:flex-col max-[899px]:items-stretch">
          <section aria-label="Printings"
            className="flex min-w-0 flex-col flex-1 gap-0 overflow-hidden rounded-lg border border-line bg-card">
            <div className="border-b border-line px-3.5 py-3 text-[12.5px] text-muted-foreground">
              {data.searched ? (
                <>
                  {intcomma(listed.count)} printings{q && ` of ${q}`}
                  {sortedBy && ` · sorted by ${sortedBy}`}
                </>
              ) : (
                <>
                  <strong className="font-medium text-foreground">Latest releases</strong>, newest sets first. Search the
                  catalog — every printing, cards and sealed products — by
                  name, set code or collector number, or list what you own.
                </>
              )}
            </div>
            <DataTable className="min-w-[760px]" framed={false} columns={columns(rarities, selectSearch, focusSearch)}
              data={listed.results} getRowId={(p) => p.id} extraChips={extraChips}
              empty={data.searched ? <NoResults q={q} suggestion={listed.suggestion ?? null} /> : "No printings."}
              rowProps={(p) => ({
                "aria-selected": selected?.id === p.id, onClick: (e) => select(e, p),
                className: cn("cursor-pointer", selected?.id === p.id && "bg-brand-bg shadow-[inset_3px_0_0_var(--color-primary)] [tbody_&]:hover:bg-brand-bg"),
              })} />
            <div className="border-t border-line px-4 py-3">
              <TableFoot>
                <span>
                  Showing {listed.results.length} of {intcomma(listed.count)} printings
                </span>
                <Pager page={listed.page} numPages={listed.num_pages} search={pageSearch} />
              </TableFoot>
            </div>
          </section>
          {selected && (
            <PrintingDetail p={selected} closeSearch={selectSearch(null)} pricesUpdatedAt={listed.prices_updated_at ?? null} />
          )}
        </div>
      )}
    </>
  );
}

/** "€0.35 · foil €1.20", one of the two, or "No price". */
function pricesLabel(p: Printing): string {
  const prices = [p.price_eur && euro(p.price_eur, 2), p.price_eur_foil && `foil ${euro(p.price_eur_foil, 2)}`].filter(Boolean);
  return prices.length ? prices.join(" · ") : "No price";
}

/** The aside of the selected printing: image, where it comes from, the prices, the copies held and the actions. */
function PrintingDetail({ p, closeSearch, pricesUpdatedAt }: {
  p: Printing; closeSearch: CatalogSearch; pricesUpdatedAt: string | null;
}) {
  const held = p.owned_qty ?? 0;
  return (
    <aside aria-label="Printing detail"
      className="flex w-[340px] min-w-0 flex-none flex-col rounded-lg border border-line bg-card max-[899px]:w-full">
      <div className="flex gap-3.5 border-b border-line p-4">
        {p.image_url ? (
          <img src={p.image_large_url || p.image_url} alt={p.name} className="h-[117px] w-[84px] flex-none rounded-md object-cover" />
        ) : (
          <span aria-hidden="true" className="h-[117px] w-[84px] flex-none rounded-md bg-surface-2" />
        )}
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <div className="flex items-start justify-between gap-2">
            <h2 className="m-0 text-base font-semibold">{p.name}<RetiredBadge inCatalog={p.in_catalog} className="ml-1.5 align-middle" /></h2>
            <PlainLink from={FROM} to="." search={closeSearch} replace aria-label="Close the detail"
              className="text-muted-foreground hover:text-foreground">
              <ClearIcon />
            </PlainLink>
          </div>
          <span className="text-[12.5px] text-muted-foreground">
            {[p.expansion_name, `${p.expansion_code.toUpperCase()}${p.number ? ` #${p.number}` : ""}`, p.rarity]
              .filter(Boolean).join(" · ")}
          </span>
          {p.variant && <span className="text-[12.5px] text-muted-foreground">{p.variant}</span>}
        </div>
      </div>
      <div className="flex flex-col gap-2 p-4">
        <div className="flex flex-col gap-0.5">
          <span className="font-mono text-[13px] font-medium tabular-nums">{pricesLabel(p)}</span>
          {pricesUpdatedAt && <span className={HINT}>Scryfall prices of {dateLong(pricesUpdatedAt)}</span>}
        </div>
        <span className="text-[13px]">
          {held > 0 ? (
            <>
              You hold <b>{intcomma(held)}</b> {held === 1 ? "copy" : "copies"}
              {p.owned_locations.length > 0 && (
                <> in {p.owned_locations.map((l, i) => (
                  <span key={l}>{i > 0 && ", "}<span className="font-mono">{l}</span></span>
                ))}</>
              )}
            </>
          ) : "You hold no copies."}
        </span>
        <div className="flex gap-2 [&>*]:flex-1">
          <PlainLink to="/inventory" search={{ q: p.name, set: p.expansion_code }}
            className={cn(buttonVariants({ size: "sm" }), "min-h-10 font-medium")}>
            View in inventory
          </PlainLink>
          <AddFromCatalog printing={p} onAdded={focusSearch} />
        </div>
      </div>
    </aside>
  );
}

/** A search with no results: the "Did you mean" suggestion, clearing. */
function NoResults({ q, suggestion }: { q: string; suggestion: string | null }) {
  return (
    <section aria-label="No results"
      className="flex flex-col items-center gap-3.5 rounded-xl border border-line bg-card px-6 py-12 text-center">
      <span aria-hidden="true" className="flex size-14 items-center justify-center rounded-[14px] bg-muted text-text-3">
        <svg width="26" height="26" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2">
          <circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5M8.5 8.5l5 5M13.5 8.5l-5 5" />
        </svg>
      </span>
      <h2 className="m-0 text-xl font-semibold">
        {q ? <>No cards match “{q}”</> : "Nothing matches these criteria."}
      </h2>
      {suggestion && (
        <p className="m-0 text-sm text-muted-foreground">
          Did you mean <PlainLink to="/catalog" search={{ q: suggestion }}
            className="font-medium text-brand">{suggestion}</PlainLink>?
        </p>
      )}
      <PlainLink to="/catalog" className={cn(buttonVariants(), "mt-1.5 min-h-10 text-[13.5px]")}>Clear filters</PlainLink>
    </section>
  );
}
