import { useQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { getRouteApi } from "@tanstack/react-router";
import { getSlips, type OrderDetail, type OrderItem, type Slips } from "../api/orders";
import FoilTag from "../components/FoilTag";
import MarketBadge, { marketName } from "../components/MarketBadge";
import PageState from "../components/PageState";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { dateLong, euro, pluralize } from "../format";
import { useDocumentTitle } from "../hooks/useDocumentTitle";
import { buyerOf, lineMeta } from "./OrderDetailPage";

/** `?ids=1,2,3` → [1, 2, 3] (anything that is not a positive id is dropped). */
export function idsParam(value: string | null | undefined): number[] {
  return (value ?? "").split(",").map(Number).filter((n) => Number.isInteger(n) && n > 0);
}

/** By storage location (no location last), then name: the order the slip is packed in. */
export function byLocation<T extends Pick<OrderItem, "location" | "name">>(items: T[]): T[] {
  return [...items].sort((a, b) =>
    (a.location ? 0 : 1) - (b.location ? 0 : 1) || a.location.localeCompare(b.location) || a.name.localeCompare(b.name));
}

/** The top bar of a print view (not printed): what it is and the Print button. */
export function PrintBar({ title, children }: { title: string; children?: ReactNode }) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-3 border-b border-line bg-card px-6 py-3 print:hidden">
      <div className="flex flex-col">
        <h1 className="m-0 text-lg font-semibold">{title}</h1>
        {children && <span className="text-[13px] text-muted-foreground">{children}</span>}
      </div>
      <Button type="button" variant="primary" onClick={() => window.print()}>Print</Button>
    </div>
  );
}

/** The paper: an A4-ish white sheet on screen, the page itself when printed. */
export const SHEET = "mx-auto my-6 w-full max-w-[800px] rounded-lg border border-line bg-card p-10 text-foreground print:m-0 print:max-w-none print:rounded-none print:border-0 print:p-0";

const route = getRouteApi("/orders/print");

/** /orders/print?ids=1,2,3: one packing slip per order, each on its own page. */
export default function PackingSlipsPrint() {
  const ids = idsParam(route.useSearch().ids);
  useDocumentTitle("Packing slips");
  const query = useQuery({ queryKey: ["order-slips", ids.join(",")], queryFn: () => getSlips(ids), enabled: ids.length > 0 });
  if (ids.length === 0) return <main className="p-10 text-center text-muted-foreground">No orders to print.</main>;
  if (!query.data) return <PageState error={query.error} />;
  const { business, orders } = query.data;
  return (
    <div className="min-h-dvh bg-background print:bg-white">
      <PrintBar title="Packing slips">
        {orders.length} order{pluralize(orders.length)} · one page each
      </PrintBar>
      <main>
        {orders.map((o) => <Slip key={o.id} business={business} order={o} />)}
      </main>
    </div>
  );
}

/** The sender is just the profile's shop name (single user: no business details, no invoices). */
function Slip({ business, order }: { business: Slips["business"]; order: OrderDetail }) {
  const items = byLocation(order.items);
  const copies = items.reduce((n, it) => n + it.quantity, 0);
  const label = "m-0 text-[11px] font-semibold tracking-[.06em] text-muted-foreground uppercase";
  return (
    <article aria-label={`Packing slip #${order.code}`} className={cn(SHEET, "flex flex-col gap-7 text-[13px] print:break-after-page")}>
      <header className="flex flex-wrap items-start justify-between gap-6">
        <div className="flex flex-col gap-0.5">
          {business.shop_name && <span className="text-base font-semibold">{business.shop_name}</span>}
        </div>
        <div className="flex flex-col items-end gap-1 text-right">
          <h2 className="m-0 text-xl font-semibold">Packing slip</h2>
          <span className="flex items-center gap-1.5">
            <MarketBadge market={order.market} className="print:border print:border-black print:bg-white print:text-black" />
            {marketName(order.market)} order <span className="font-mono">#{order.code}</span>
          </span>
          {order.paid_at && <span className="text-muted-foreground">Paid {dateLong(order.paid_at)}</span>}
        </div>
      </header>

      <section aria-label="Ship to" className="flex flex-wrap gap-10">
        <div className="flex flex-col gap-0.5">
          <h3 className={label}>Ship to</h3>
          {order.address_lines.length > 0
            ? order.address_lines.map((l, i) => <span key={i} className={i === 0 ? "font-semibold" : undefined}>{l}</span>)
            : <span className="font-semibold">{buyerOf(order)}</span>}
        </div>
        <div className="flex flex-col gap-0.5">
          <h3 className={label}>Shipping</h3>
          <span>{order.via_cardtrader_zero ? "CardTrader Zero · to hub" : order.shipping_method || "—"}{order.tracked && " · tracked"}</span>
          {order.tracking_code && <span className="font-mono">{order.tracking_code}</span>}
          {order.buyer_username && <span className="text-muted-foreground">Buyer: {order.buyer_username}</span>}
        </div>
      </section>

      <table className="w-full border-collapse">
        <thead>
          <tr className="border-b border-foreground text-left text-[11px] tracking-[.06em] text-muted-foreground uppercase">
            <th scope="col" className="py-1.5 pr-3 font-semibold">Location</th>
            <th scope="col" className="py-1.5 pr-3 text-right font-semibold">Qty</th>
            <th scope="col" className="py-1.5 pr-3 font-semibold">Item</th>
            <th scope="col" className="py-1.5 text-right font-semibold">Price</th>
          </tr>
        </thead>
        <tbody>
          {items.map((it) => (
            <tr key={it.id} className="border-b border-line align-top">
              <td className="py-2 pr-3 font-mono">{it.location || "—"}</td>
              <td className="py-2 pr-3 text-right font-mono tabular-nums">{it.quantity}</td>
              <td className="py-2 pr-3">
                <span className="font-medium">{it.name}</span>
                {it.foil && <FoilTag />}
                {lineMeta(it) && <span className="block text-xs text-muted-foreground">{lineMeta(it)}</span>}
              </td>
              <td className="py-2 text-right font-mono tabular-nums">{it.price !== null ? euro(it.price, 2) : "—"}</td>
            </tr>
          ))}
          {items.length === 0 && (
            <tr><td colSpan={4} className="py-4 text-center text-muted-foreground">No items on this order.</td></tr>
          )}
        </tbody>
      </table>

      <SlipTotals order={order} copies={copies} />
    </article>
  );
}

/** Items count, then the money the market gives: articles, shipping, fee and net (or just the total). */
function SlipTotals({ order, copies }: { order: OrderDetail; copies: number }) {
  const rows: [string, string, boolean?][] = [];
  if (order.items_total !== null) rows.push(["Articles", euro(order.items_total, 2)]);
  if (order.shipping_cost !== null) rows.push(["Shipping", euro(order.shipping_cost, 2)]);
  if (order.net !== null || order.items_total !== null) {
    if (order.total !== null) rows.push(["Total paid", euro(order.total, 2), true]);
  } else if (order.total !== null) rows.push(["Total", euro(order.total, 2), true]);
  if (order.market_fee !== null) rows.push([`${marketName(order.market)} fee`, `−${euro(order.market_fee, 2)}`]);
  if (order.net !== null) rows.push(["Net", euro(order.net, 2), true]);
  return (
    <dl aria-label="Totals" className="m-0 ml-auto flex w-full max-w-[300px] flex-col gap-1">
      <div className="flex justify-between gap-4">
        <dt className="text-muted-foreground">Items</dt>
        <dd className="m-0 font-mono tabular-nums">{copies} cop{copies === 1 ? "y" : "ies"}</dd>
      </div>
      {rows.map(([name, value, strong]) => (
        <div key={name} className={cn("flex justify-between gap-4", strong && "font-semibold")}>
          <dt className={strong ? undefined : "text-muted-foreground"}>{name}</dt>
          <dd className="m-0 font-mono tabular-nums">{value}</dd>
        </div>
      ))}
    </dl>
  );
}
