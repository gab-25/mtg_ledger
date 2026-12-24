import { useQuery } from "@tanstack/react-query";
import { getRouteApi } from "@tanstack/react-router";
import { getPickList } from "../api/orders";
import FoilTag from "../components/FoilTag";
import MarketBadge from "../components/MarketBadge";
import PageState from "../components/PageState";
import { cn } from "@/lib/utils";
import { dateTime, pluralize } from "../format";
import { useDocumentTitle } from "../hooks/useDocumentTitle";
import { idsParam, PrintBar, SHEET } from "./PackingSlipsPrint";

const route = getRouteApi("/orders/pick-list");

/** /orders/pick-list?ids=1,2,3: the items of the selected orders merged and sorted by location (the server's
 * order), with a box to tick on paper and the orders each line goes to. */
export default function PickListPrint() {
  const ids = idsParam(route.useSearch().ids);
  useDocumentTitle("Pick list");
  const query = useQuery({ queryKey: ["order-pick-list", ids.join(",")], queryFn: () => getPickList(ids), enabled: ids.length > 0 });
  if (ids.length === 0) return <main className="p-10 text-center text-muted-foreground">No orders to pick.</main>;
  if (!query.data) return <PageState error={query.error} />;
  const { orders, lines } = query.data;
  const copies = lines.reduce((n, l) => n + l.quantity, 0);
  const summary = `${orders.length} order${pluralize(orders.length)} · ${lines.length} line${pluralize(lines.length)} · ${copies} cop${copies === 1 ? "y" : "ies"}`;
  return (
    <div className="min-h-dvh bg-background print:bg-white">
      <PrintBar title="Combined pick list">{summary}</PrintBar>
      <main className={cn(SHEET, "flex flex-col gap-5 text-[13px]")}>
        <header className="flex flex-wrap items-end justify-between gap-4">
          <div className="flex flex-col gap-1">
            <h2 className="m-0 text-xl font-semibold">Pick list</h2>
            <span className="text-muted-foreground">{summary} · {dateTime(new Date().toISOString())}</span>
          </div>
          <ul aria-label="Orders" className="m-0 flex max-w-[420px] list-none flex-wrap justify-end gap-x-3 gap-y-1 p-0">
            {orders.map((o) => (
              <li key={o.id} className="flex items-center gap-1">
                <MarketBadge market={o.market} className="print:border print:border-black print:bg-white print:text-black" />
                <span className="font-mono">#{o.code}</span>
              </li>
            ))}
          </ul>
        </header>
        <table className="w-full border-collapse">
          <thead>
            <tr className="border-b border-foreground text-left text-[11px] tracking-[.06em] text-muted-foreground uppercase">
              <th scope="col" className="w-8 py-1.5"><span className="sr-only">Picked</span></th>
              <th scope="col" className="py-1.5 pr-3 font-semibold">Location</th>
              <th scope="col" className="py-1.5 pr-3 text-right font-semibold">Qty</th>
              <th scope="col" className="py-1.5 pr-3 font-semibold">Item</th>
              <th scope="col" className="py-1.5 font-semibold">Orders</th>
            </tr>
          </thead>
          <tbody>
            {lines.map((l, i) => {
              const meta = [l.expansion, l.condition, l.language].filter(Boolean).join(" · ");
              return (
                <tr key={i} className="border-b border-line align-top break-inside-avoid">
                  <td className="py-2">
                    {/* A box to tick with a pen; already ticked when every copy was picked on screen. */}
                    <span role="img" aria-label={l.picked ? "Picked" : "Not picked"}
                      className="inline-flex size-4 items-center justify-center rounded-[3px] border-[1.5px] border-foreground text-[11px] leading-none">
                      {l.picked ? "✓" : ""}
                    </span>
                  </td>
                  <td className="py-2 pr-3 font-mono font-medium">{l.location || "—"}</td>
                  <td className="py-2 pr-3 text-right font-mono tabular-nums">{l.quantity}</td>
                  <td className="py-2 pr-3">
                    <span className="font-medium">{l.name}</span>
                    {l.foil && <FoilTag />}
                    {meta && <span className="block text-xs text-muted-foreground">{meta}</span>}
                  </td>
                  <td className="py-2 font-mono text-xs">{l.orders.map((c) => `#${c}`).join(", ")}</td>
                </tr>
              );
            })}
            {lines.length === 0 && (
              <tr><td colSpan={5} className="py-4 text-center text-muted-foreground">Nothing to pick.</td></tr>
            )}
          </tbody>
        </table>
      </main>
    </div>
  );
}
