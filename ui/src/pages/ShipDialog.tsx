import { useQueryClient } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import type { OrderRow } from "../api/orders";
import MarketBadge from "../components/MarketBadge";
import StatusPill from "../components/StatusPill";
import { Button } from "@/components/ui/button";
import { Dialog, DialogClose, DialogContent } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { HINT } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { useExtension } from "../extension";
import { pluralize } from "../format";
import { buyerOf } from "./OrderDetailPage";

type RowState = { status: "idle" | "working" | "ok" | "error"; error?: string };

/** A tracking code is needed for tracked services (and CardTrader Zero, shipped to the hub with one). */
const needsTracking = (o: OrderRow) => o.tracked || o.via_cardtrader_zero;

/**
 * ModalShip: marks the selected orders shipped, one after the other, through the browser extension (the only way to
 * ship on Cardmarket and CardTrader), each with its tracking code. Rows show their progress and result; the failed
 * ones can be tried again. `onShipped` runs once a run is over (the caller clears its selection).
 */
export default function ShipDialog({ orders, open, onOpenChange, onShipped }: {
  orders: OrderRow[]; open: boolean; onOpenChange: (open: boolean) => void; onShipped?: () => void;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      {open && (
        <DialogContent
          title={`Mark ${orders.length} order${pluralize(orders.length)} as shipped`}
          description="Add tracking where there is one. Buyers get it on Cardmarket or CardTrader as soon as you confirm."
          className="w-[min(760px,calc(100vw-48px))]"
        >
          <ShipForm orders={orders} onShipped={onShipped} />
        </DialogContent>
      )}
    </Dialog>
  );
}

function ShipForm({ orders, onShipped }: { orders: OrderRow[]; onShipped?: () => void }) {
  const extension = useExtension();
  const queryClient = useQueryClient();
  const [tracking, setTracking] = useState<Record<number, string>>({});
  const [rows, setRows] = useState<Record<number, RowState>>({});
  const [running, setRunning] = useState(false);
  const ready = extension.available && extension.paired;
  const state = (o: OrderRow): RowState => rows[o.id] ?? { status: "idle" };
  const pending = orders.filter((o) => state(o).status !== "ok");
  const missing = pending.filter((o) => needsTracking(o) && !(tracking[o.id] ?? "").trim());
  const finished = orders.length > 0 && pending.length === 0;

  async function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    if (!ready || running || missing.length || !pending.length) return;
    setRunning(true);
    // One at a time: the extension drives a market tab, page by page.
    for (const o of pending) {
      setRows((prev) => ({ ...prev, [o.id]: { status: "working" } }));
      const result = await extension.ship({ market: o.market, market_order_id: o.market_order_id, tracking_code: (tracking[o.id] ?? "").trim() });
      setRows((prev) => ({ ...prev, [o.id]: result.ok ? { status: "ok" } : { status: "error", error: result.error } }));
    }
    setRunning(false);
    await queryClient.invalidateQueries();
    onShipped?.();
  }

  const failed = orders.filter((o) => state(o).status === "error").length;
  const note = !ready
    ? extension.available
      ? "Orders are marked shipped by the CardLedger extension: pair it with your account (Account → Connected markets) to ship from here."
      : "Orders are marked shipped by the CardLedger browser extension: install it and pair it (Account → Connected markets) to ship from here."
    : missing.length
      ? `${missing.length} tracking number${pluralize(missing.length)} missing (${[...new Set(missing.map((o) => o.shipping_method || "tracked"))].join(", ")}).`
      : failed && !running
        ? `${failed} order${pluralize(failed)} could not be marked as shipped: fix the problem and try again.`
        : "Keep Cardmarket and CardTrader signed in in this browser: the extension ships each order on its market.";

  return (
    <form onSubmit={submit} className="flex flex-col gap-5" aria-label="Ship orders">
      <ul className="m-0 flex list-none flex-col overflow-hidden rounded-lg border border-line p-0">
        {orders.map((o) => {
          const s = state(o);
          const tracked = needsTracking(o);
          const id = `ship-tracking-${o.id}`;
          return (
            <li key={o.id} aria-label={`Order #${o.code}`}
              className="grid items-center gap-x-3 gap-y-2 border-b border-line px-3.5 py-3 last:border-b-0 grid-cols-[auto_minmax(0,1fr)_140px_220px]">
              <MarketBadge market={o.market} />
              <span className="flex min-w-0 flex-col">
                <span className="font-mono text-[13px] font-medium">#{o.code}</span>
                <span className="truncate text-xs text-muted-foreground">
                  {[buyerOf(o), o.ship_country_code].filter(Boolean).join(" · ")}
                </span>
              </span>
              <span className="text-[12.5px] text-muted-foreground">
                {o.via_cardtrader_zero ? "CT Zero · to hub" : o.shipping_method || "Shipping method n/a"}
                {o.tracked && " · tracked"}
              </span>
              <span className="flex flex-col gap-1">
                <label htmlFor={id} className="sr-only">Tracking number for #{o.code}</label>
                <Input id={id} value={tracking[o.id] ?? ""} className="min-h-9 font-mono text-[13px]"
                  placeholder={tracked ? "Scan or type tracking" : "No tracking for this service"}
                  required={tracked} aria-invalid={tracked && !(tracking[o.id] ?? "").trim() ? true : undefined}
                  disabled={running || s.status === "ok"}
                  onChange={(e) => setTracking((prev) => ({ ...prev, [o.id]: e.target.value }))} />
                <RowStatus state={s} />
              </span>
            </li>
          );
        })}
      </ul>
      <footer className="flex flex-wrap items-center justify-end gap-3">
        <span id="ship-note" role="status" className={cn(HINT, "mr-auto flex-[1_1_240px]", (missing.length || failed || !ready) && "text-warn")}>
          {finished ? `${orders.length} order${pluralize(orders.length)} marked as shipped.` : note}
        </span>
        <DialogClose asChild>
          <Button type="button" variant="ghost" disabled={running}>{finished ? "Close" : "Cancel"}</Button>
        </DialogClose>
        {!finished && (
          <Button type="submit" variant="primary" disabled={!ready || running || missing.length > 0}
            aria-describedby="ship-note">
            {running ? "Shipping…" : failed ? "Try again" : "Confirm shipment"}
          </Button>
        )}
      </footer>
    </form>
  );
}

function RowStatus({ state }: { state: RowState }) {
  if (state.status === "working") return <StatusPill tone="info">Marking as shipped…</StatusPill>;
  if (state.status === "ok") return <StatusPill tone="ok">Shipped</StatusPill>;
  if (state.status === "error") return <StatusPill tone="bad" className="whitespace-normal">{state.error ? `Failed: ${state.error}` : "Failed"}</StatusPill>;
  return null;
}
