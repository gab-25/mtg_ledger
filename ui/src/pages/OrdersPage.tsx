import { useQuery } from "@tanstack/react-query";
import type { ColumnDef } from "@tanstack/react-table";
import { useMemo, useState } from "react";
import { getRouteApi, useNavigate } from "@tanstack/react-router";
import { PlainLink } from "@/router/PlainLink";
import { ORDER_STAGES, type OrdersSearch } from "@/router/schemas";
import { toParams } from "@/router/search";
import { parseList } from "@/table/params";
import { hasColumnFilters } from "@/table/useTableSearch";
import { getOrder, getOrders, packOrder, type OrderDetail, type OrderRow, type Orders } from "../api/orders";
import DataTable, { type FilterSpec } from "../components/DataTable";
import MarketBadge, { marketName } from "../components/MarketBadge";
import PageState from "../components/PageState";
import { tabClass } from "../components/StatusPill";
import { PageHead } from "../components/Header";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { HINT, NUM } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { useAction } from "../actions";
import { euro, intcomma, naturalday, naturaltime, pluralize } from "../format";
import { useDocumentTitle } from "../hooks/useDocumentTitle";
import { MARKETS } from "./MarketFilter";
import { buyerOf, OrderStatus, OrderTotals, PANEL_H2, PickList, pickedCopies, usePicked } from "./OrderDetailPage";
import ShipDialog from "./ShipDialog";
import { useShownGame } from "../game";

/** The order's pack number, as a chip (only while it can be shipped). */
function PackChip({ order }: { order: Pick<OrderRow, "packing_number" | "can_ship"> }) {
  if (!order.packing_number || !order.can_ship) return null;
  return (
    <span className="inline-block min-w-[44px] rounded-sm bg-muted px-1.5 py-0.5 text-center font-mono text-[11.5px] font-medium tabular-nums text-foreground">
      <span className="sr-only">Pack </span>
      {order.packing_number}
    </span>
  );
}

const where = (o: Pick<OrderRow, "ship_city" | "ship_country_code">) => [o.ship_city, o.ship_country_code].filter(Boolean).join(", ");
const shipping = (o: OrderRow) => `${o.shipping_method || "Shipping method n/a"}${o.tracked ? " · tracked" : ""}`;

const route = getRouteApi("/_app/$game/orders/");
/** Where the page's links start from: `to="."` is the Orders with another query. */
const FROM = "/$game/orders/";

/** The Orders with another tab: no aside, the other filters kept. */
const tabSearch = (search: OrdersSearch, tab: OrdersSearch["tab"]): OrdersSearch => ({ ...search, tab, order: undefined });

/** The statuses (stages) of the Status column's filter. */
const STAGE_LABELS: Record<(typeof ORDER_STAGES)[number], string> = {
  to_pack: "To pack", picking: "Picking", packed: "Packed", shipped: "Shipped", issue: "Issue",
};
const MARKET_FILTER: FilterSpec = {
  kind: "enum", param: "market", label: "Market", options: MARKETS.map((value) => ({ value, label: marketName(value) })),
};

/** The mockup's Orders: tabs (To pack / Packed / Shipped / Issues), the orders table with a selection to print, pick
 * or ship in bulk, and the selected order's pick list. Sorting and filters are the columns' (server side). */
export default function OrdersPage() {
  useDocumentTitle("Orders");
  const search = route.useSearch();
  const { order: _order, ...filters } = search;
  const params = toParams(filters);
  const paramsKey = params.toString();
  // The orders are the same for every game; the previous list stays on screen while the next loads.
  const query = useQuery({ queryKey: ["orders", paramsKey], queryFn: () => getOrders(params), placeholderData: (prev) => prev });
  if (!query.data) return <PageState error={query.error} />;
  // A new tab or filter starts with nothing selected.
  return <OrdersView key={paramsKey} data={query.data} />;
}

function OrdersView({ data }: { data: Orders }) {
  const search = route.useSearch();
  const aside = search.order ?? null;
  const { tab, tabs, results, orders_synced_at: synced } = data;
  const markets = parseList(search.market);
  // Column filters (beyond the tab and the order shown) mean no "All packed" screen.
  const { tab: _tab, order: _order, ...columnSearch } = search;
  const filtered = hasColumnFilters(columnSearch);
  const [picked, setPicked] = useState<Set<number>>(() => new Set());
  // The orders in the ship dialog, kept while it is open (the selection clears once they are shipped).
  const [shipOrders, setShipOrders] = useState<OrderRow[] | null>(null);
  // Only the orders still listed (after a sync or a ship some may be gone).
  const selected = results.filter((o) => picked.has(o.id));
  const ids = selected.map((o) => o.id);
  const shippable = selected.filter((o) => o.can_ship);
  const allPacked = tab === "to_pack" && results.length === 0 && !filtered;
  const countries = useMemo(
    () => [...new Set([...results.map((o) => o.ship_country_code).filter(Boolean), ...parseList(search.country)])].sort(),
    [results, search.country],
  );

  function select(id: number, on: boolean) {
    setPicked((prev) => {
      const next = new Set(prev);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });
  }

  return (
    <>
      <PageHead
        title="Orders"
        meta={<span className="font-sans text-[13px]">Paid orders from Cardmarket and CardTrader, ready to pick by storage location.</span>}
        actions={<span className={HINT}>{synced ? `Synced ${naturaltime(synced)}` : "Orders never synced"}</span>}
      />

      <nav className="flex flex-wrap gap-1 border-b border-line" aria-label="Order status">
        {tabs.map((t) => (
          <PlainLink
            key={t.key}
            from={FROM}
            to="."
            search={tabSearch(search, t.key as OrdersSearch["tab"])}
            current={t.key === tab ? "true" : false}
            className={cn(tabClass(t.key === tab), "flex-none whitespace-nowrap")}
          >
            {t.label}{" "}
            <span
              {...(t.key === "issues" && t.count ? { "data-variant": "error" } : {})}
              className="font-mono text-[11px] text-muted-foreground tabular-nums data-[variant=error]:text-danger"
            >
              {intcomma(t.count)}
            </span>
          </PlainLink>
        ))}
      </nav>

      {selected.length > 0 && (
        <section aria-label="Selected orders" className="flex flex-wrap items-center gap-2 rounded-lg border border-brand-line bg-brand-bg px-3.5 py-2">
          <span className="mr-auto text-[13px] font-medium">
            {selected.length} order{pluralize(selected.length)} selected
            <Button type="button" variant="ghost" size="sm" className="ml-2 min-h-8" onClick={() => setPicked(new Set())}>Clear</Button>
          </span>
          <Button asChild size="sm">
            <PlainLink to="/orders/print" search={{ ids: ids.join(",") }} target="_blank" rel="noopener">Print packing slips ({selected.length})</PlainLink>
          </Button>
          <Button asChild size="sm">
            <PlainLink to="/orders/pick-list" search={{ ids: ids.join(",") }} target="_blank" rel="noopener">Combined pick list</PlainLink>
          </Button>
          <Button type="button" variant="primary" size="sm" disabled={shippable.length === 0} onClick={() => setShipOrders(shippable)}
            title={shippable.length ? undefined : "None of the selected orders can be shipped"}>
            Mark {shippable.length} as shipped
          </Button>
        </section>
      )}

      {allPacked ? (
        <AllPacked markets={markets} shippedToday={data.stats.shipped_today} search={tabSearch(search, "shipped")} />
      ) : (
        <div className="flex flex-wrap items-start gap-4">
          <OrderTable orders={results} aside={aside} show={(id) => ({ ...search, order: id })} selected={picked} select={select}
            countries={countries} selectAll={(on) => setPicked(on ? new Set(results.map((o) => o.id)) : new Set())} />
          <OrderAside pk={aside} />
        </div>
      )}

      <ShipDialog orders={shipOrders ?? []} open={shipOrders !== null} onOpenChange={(open) => !open && setShipOrders(null)}
        onShipped={() => setPicked(new Set())} />
    </>
  );
}

/** EmptyOrders: nothing left to pack. */
function AllPacked({ markets, shippedToday, search }: { markets: string[]; shippedToday: number; search: OrdersSearch }) {
  return (
    <section aria-labelledby="all-packed" className="flex flex-col items-center gap-3.5 rounded-xl border border-line bg-card px-6 py-12 text-center">
      <span className="flex size-14 items-center justify-center rounded-[14px] bg-ok-bg text-ok">
        <svg width="28" height="28" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
          <path d="m5 12 5 5 9-10" />
        </svg>
      </span>
      <h2 id="all-packed" className="m-0 text-xl font-semibold">All packed</h2>
      <p className="m-0 max-w-[440px] text-sm leading-normal text-muted-foreground">
        No paid orders waiting on {markets.length === 1 ? marketName(markets[0] as "cm" | "ct") : "either market"}. New ones land here when you sync the market on the Sync page.
      </p>
      <div className="mt-1.5 flex flex-wrap justify-center gap-2">
        <Button asChild className="min-h-10 text-[13.5px]">
          <PlainLink from={FROM} to="." search={search}>{shippedToday ? `See today’s ${intcomma(shippedToday)} shipped` : "See shipped orders"}</PlainLink>
        </Button>
      </div>
    </section>
  );
}

type Selection = { selected: ReadonlySet<number>; select: (id: number, on: boolean) => void; selectAll: (on: boolean) => void };

const columns = (orders: OrderRow[], sel: Selection, countries: string[]): ColumnDef<OrderRow>[] => {
  const count = orders.filter((o) => sel.selected.has(o.id)).length;
  return [
    {
      id: "select", meta: { className: "w-9" },
      header: () => (
        <Checkbox aria-label="Select all orders" disabled={orders.length === 0}
          checked={count > 0 && count === orders.length ? true : count > 0 ? "indeterminate" : false}
          onCheckedChange={(v) => sel.selectAll(v === true)} />
      ),
      cell: ({ row: { original: o } }) => (
        <span onClick={(e) => e.stopPropagation()}>
          <Checkbox aria-label={`Select order #${o.code}`} checked={sel.selected.has(o.id)} onCheckedChange={(v) => sel.select(o.id, v === true)} />
        </span>
      ),
    },
    {
      id: "code", header: "Order", meta: { sort: "code", filters: [{ kind: "text", param: "code", label: "Order" }], className: "whitespace-nowrap" },
      cell: ({ row: { original: o } }) => <OrderCode order={o} />,
    },
    { id: "market", header: "Market", meta: { sort: "market", filters: [MARKET_FILTER] }, cell: ({ row: { original: o } }) => <MarketBadge market={o.market} /> },
    {
      id: "buyer", header: "Buyer",
      meta: {
        sort: "buyer", className: "whitespace-nowrap",
        filters: [
          { kind: "text", param: "buyer", label: "Buyer" },
          { kind: "enum", param: "country", label: "Country", options: countries.map((value) => ({ value, label: value })) },
        ],
      },
      cell: ({ row: { original: o } }) => (
        <>
          {buyerOf(o)}
          {o.ship_country_code && <span className="ml-1.5 text-[11.5px] text-muted-foreground">{o.ship_country_code}</span>}
        </>
      ),
    },
    {
      id: "items", header: "Items", meta: { sort: "items", filters: [{ kind: "range", param: "items", label: "Items" }], align: "right", className: NUM },
      cell: ({ row: { original: o } }) => o.size,
    },
    {
      id: "value", header: "Value", meta: { sort: "value", filters: [{ kind: "range", param: "value", label: "Value" }], align: "right", className: NUM },
      cell: ({ row: { original: o } }) => (o.total !== null ? euro(o.total, 2) : "—"),
    },
    {
      id: "shipping", header: "Shipping", meta: { filters: [{ kind: "text", param: "shipping", label: "Shipping" }], className: "text-[12.5px] whitespace-nowrap" },
      cell: ({ row: { original: o } }) => (o.via_cardtrader_zero ? "CT Zero · to hub" : shipping(o)),
    },
    {
      id: "paid", header: "Paid", meta: { sort: "paid", filters: [{ kind: "dates", param: "paid", label: "Paid" }], className: "text-[12.5px] whitespace-nowrap text-text-3" },
      cell: ({ row: { original: o } }) => (
        <span {...(o.due === "overdue" ? { "data-tone": "bad" } : {})} className="data-[tone=bad]:text-danger">
          {o.sent_at ? `Sent ${naturalday(o.sent_at)}` : o.paid_at ? naturaltime(o.paid_at) : "—"}
        </span>
      ),
    },
    {
      id: "stage", header: "Status",
      meta: { filters: [{ kind: "enum", param: "stage", label: "Status", options: ORDER_STAGES.map((value) => ({ value, label: STAGE_LABELS[value] })) }] },
      cell: ({ row: { original: o } }) => <OrderStatus order={o} />,
    },
  ];
};

function OrderCode({ order: o }: { order: OrderRow }) {
  const game = useShownGame();
  return (
    <span className="flex items-center gap-2.5">
      <PlainLink to="/$game/orders/$pk" params={{ game, pk: o.id }} className="font-mono font-medium text-foreground no-underline hover:text-brand"
        onClick={(e) => e.stopPropagation()}>
        #{o.code}
      </PlainLink>
      <PackChip order={o} />
    </span>
  );
}

/** Desktop: one dense row per order; clicking a row shows it in the aside (the code links to the order's page). */
function OrderTable({ orders, aside, show, selected, select, selectAll, countries }: {
  orders: OrderRow[]; aside: number | null; show: (id: number) => OrdersSearch;
  selected: Set<number>; select: (id: number, on: boolean) => void; selectAll: (on: boolean) => void; countries: string[];
}) {
  const navigate = useNavigate({ from: FROM });
  return (
    <section aria-label="Orders" className="min-w-0 flex-[999_1_560px] overflow-auto rounded-lg border border-line bg-card">
      <DataTable className="min-w-[820px] text-[13px] [&_td:not([colspan])]:py-2.5" framed={false} columns={columns(orders, { selected, select, selectAll }, countries)} data={orders}
        getRowId={(o) => String(o.id)} empty="No orders here."
        rowProps={(o) => ({
          "aria-selected": o.id === aside,
          className: "cursor-pointer aria-selected:bg-brand-bg aria-selected:shadow-[inset_3px_0_0_var(--color-primary)]",
          onClick: () => void navigate({ to: ".", search: show(o.id), replace: true }),
        })} />
    </section>
  );
}

/** Desktop aside "Order detail": the selected order's header, pick list by location (ticks saved) and totals. */
function OrderAside({ pk }: { pk: number | null }) {
  const query = useQuery({ queryKey: ["order", pk], queryFn: () => getOrder(pk!), enabled: pk !== null });
  const box = "flex min-w-0 flex-[1_1_360px] flex-col overflow-hidden rounded-lg border border-line bg-card";
  if (pk === null) {
    return (
      <aside aria-label="Order detail" className={box}>
        <p className="m-0 px-5 py-10 text-center text-[13px] text-muted-foreground">Select an order to see its pick list.</p>
      </aside>
    );
  }
  return (
    <aside aria-label="Order detail" className={box}>
      {query.data ? <OrderPreview key={query.data.id} order={query.data} /> : <PageState error={query.error} />}
    </aside>
  );
}

function OrderPreview({ order }: { order: OrderDetail }) {
  const game = useShownGame();
  const [picked, toggle] = usePicked(order);
  const { copies, done } = pickedCopies(order.items, picked);
  const navigate = useNavigate({ from: FROM });
  const pack = useAction((force: boolean) => packOrder(order.id, force), { navigates: true });
  const line = [
    order.shipping_method || "Shipping method n/a",
    order.tracked && "tracked",
    order.paid_at && `paid ${naturaltime(order.paid_at)}`,
  ].filter(Boolean).join(" · ");
  const canPack = order.can_ship && (order.stage === "to_pack" || order.stage === "picking");

  function markPacked() {
    const force = done < copies;
    if (force && !window.confirm(`Only ${done} of ${copies} copies are ticked. Mark the order packed anyway?`)) return;
    pack.mutate(force, {
      // On to the next order to pack, if any.
      onSuccess: (result) => void navigate({ to: ".", search: (prev) => ({ ...prev, order: result.next_id ?? undefined }), replace: true }),
    });
  }

  return (
    <>
      <div className="flex flex-col gap-1.5 border-b border-line p-4">
        <div className="flex items-baseline justify-between gap-2">
          <h2 className="m-0 font-mono text-base font-semibold">
            <span className="sr-only">Order</span> #{order.code}
          </h2>
          <OrderStatus order={order} />
        </div>
        <span className="flex items-center gap-1.5 text-[13px]">
          <MarketBadge market={order.market} />
          <span>
            {buyerOf(order)}
            {where(order) && ` · ${where(order)}`}
          </span>
        </span>
        <span className="text-[12.5px] text-muted-foreground">{line}</span>
      </div>
      <div className="flex items-center justify-between gap-3 px-4 pt-3 pb-1">
        <h3 className={PANEL_H2}>Pick list · by location</h3>
        <span className="font-mono text-xs text-muted-foreground tabular-nums">{done} / {copies} copies</span>
      </div>
      <PickList items={order.items} picked={picked} toggle={toggle} idPrefix="aside-pick" />
      <OrderTotals order={order} className="mt-2 border-t border-line px-4 py-3.5" />
      <div className="flex flex-wrap gap-2 px-4 pb-4">
        <Button asChild className="min-h-10 flex-1 text-[13px]">
          <PlainLink to="/orders/print" search={{ ids: String(order.id) }} target="_blank" rel="noopener">Packing slip</PlainLink>
        </Button>
        {canPack ? (
          <Button type="button" variant="primary" className="min-h-10 flex-1 text-[13px]" disabled={pack.isPending} onClick={markPacked}>
            Mark packed
          </Button>
        ) : (
          <Button asChild variant="primary" className="min-h-10 flex-1 text-[13px]">
            <PlainLink to="/$game/orders/$pk" params={{ game, pk: order.id }}>Open order</PlainLink>
          </Button>
        )}
      </div>
    </>
  );
}
