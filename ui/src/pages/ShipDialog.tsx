import { useEffect, useState, type FormEvent } from "react";
import type { OrderRow } from "../api/orders";
import MarketBadge from "../components/MarketBadge";
import StatusPill from "../components/StatusPill";
import { useShipJob } from "../components/useShipJob";
import { Button } from "@/components/ui/button";
import { Dialog, DialogClose, DialogContent } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { HINT } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { pluralize } from "../format";
import { buyerOf } from "./OrderDetailPage";

type RowState = { status: "idle" | "working" | "ok" | "error"; error?: string };

/** A tracking code is needed for tracked services (and CardTrader Zero, shipped to the hub with one). */
const needsTracking = (o: OrderRow) => o.tracked || o.via_cardtrader_zero;

/**
 * ModalShip: marks the selected orders shipped, one after the other, from the app (a backend job drives the market
 * windows), each with its tracking code. Rows show their progress and result; the failed ones can be tried again. `onShipped` runs once a run is over (the caller clears its selection).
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
  const job = useShipJob();
  const [tracking, setTracking] = useState<Record<number, string>>({});
  const [shipped, setShipped] = useState<Set<number>>(new Set());
  const [inRun, setInRun] = useState<Set<number>>(new Set());
  const running = job.running;
  const results = new Map((job.status?.results ?? []).map((r) => [r.id, r]));
  // Orders that went through stay done across retries (a retry only sends the failed ones).
  useEffect(() => {
    const ok = (job.status?.results ?? []).filter((r) => r.ok).map((r) => r.id);
    if (ok.some((id) => !shipped.has(id))) setShipped((prev) => new Set([...prev, ...ok]));
  }, [job.status, shipped]);
  const state = (o: OrderRow): RowState => {
    if (shipped.has(o.id)) return { status: "ok" };
    const r = results.get(o.id);
    if (r) return r.ok ? { status: "ok" } : { status: "error", error: r.error ?? undefined };
    return running && inRun.has(o.id) ? { status: "working" } : { status: "idle" };
  };
  const pending = orders.filter((o) => state(o).status !== "ok");
  const missing = pending.filter((o) => needsTracking(o) && !(tracking[o.id] ?? "").trim());
  const finished = orders.length > 0 && pending.length === 0;

  async function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    if (running || missing.length || !pending.length) return;
    setInRun(new Set(pending.map((o) => o.id)));
    const outcome = await job.run(
      pending.map((o) => ({ id: o.id, tracking_code: (tracking[o.id] ?? "").trim() })),
      pending.map((o) => o.market),
    );
    if (outcome.status && !outcome.aborted) onShipped?.();
  }

  const failed = orders.filter((o) => state(o).status === "error").length;
  const note = job.problem
    ? job.problem
    : missing.length
      ? `${missing.length} tracking number${pluralize(missing.length)} missing (${[...new Set(missing.map((o) => o.shipping_method || "tracked"))].join(", ")}).`
      : failed && !running
        ? `${failed} order${pluralize(failed)} could not be marked as shipped: fix the problem and try again.`
        : "Each order is marked shipped on its market from the app.";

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
        <span id="ship-note" role="status" className={cn(HINT, "mr-auto flex-[1_1_240px]", (missing.length || failed || job.problem) && "text-warn")}>
          {finished ? `${orders.length} order${pluralize(orders.length)} marked as shipped.` : note}
        </span>
        <DialogClose asChild>
          <Button type="button" variant="ghost" disabled={running}>{finished ? "Close" : "Cancel"}</Button>
        </DialogClose>
        {!finished && (
          <Button type="submit" variant="primary" disabled={running || missing.length > 0}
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
