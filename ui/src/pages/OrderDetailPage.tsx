import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { getRouteApi, useNavigate } from "@tanstack/react-router";
import { PlainLink } from "@/router/PlainLink";
import { useShownGame } from "../game";
import {
  getOrder, packOrder, reportIssue, setPicked as savePicked, unpackOrder, type OrderDetail, type OrderItem, type OrderRow,
} from "../api/orders";
import { useAction } from "../actions";
import StatusPill, { type Tone } from "../components/StatusPill";
import { Alert } from "@/components/ui/alert";
import { Dialog, DialogClose, DialogContent } from "@/components/ui/dialog";
import Field from "../components/Field";
import FoilTag from "../components/FoilTag";
import MarketBadge, { marketName } from "../components/MarketBadge";
import { Button } from "@/components/ui/button";
import { Card, CardTitle } from "@/components/ui/card";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { EMPTY, FACTS, HINT, NOTE, SUB } from "@/lib/styles";
import { cn } from "@/lib/utils";
import PageState from "../components/PageState";
import { dateTime, euro, naturaltime } from "../format";
import { useDocumentTitle } from "../hooks/useDocumentTitle";
import { useExtension } from "../extension";
import { useNotify } from "../notifications";

/** Small uppercase grey heading inside the order panel (mockup's "Pick list"). */
export const PANEL_H2 = "m-0 text-xs font-semibold tracking-[.05em] text-text-3 uppercase";

/** The buyer as the lists show it: the real name when the market gives it, else the username. */
export const buyerOf = (o: Pick<OrderRow, "buyer_name" | "buyer_username">) => o.buyer_name || o.buyer_username || "—";

/** The money of an order: articles, shipping and the market's fee when the market gives them, then "Net to you"
 * (or the total, "Total to you", when there is no net); nothing without any of them. */
export function OrderTotals({ order, className }: { order: OrderRow; className?: string }) {
  const line = "flex items-center justify-between gap-3";
  const amount = "font-mono tabular-nums print:text-black";
  const rows = ([
    ["Articles", order.items_total],
    ["Shipping", order.shipping_cost],
    [`${marketName(order.market)} fee`, order.market_fee, true],
  ] as [string, string | null, boolean?][]).filter(([, value]) => value !== null);
  const [lastLabel, last] = order.net !== null ? ["Net to you", order.net] : ["Total to you", order.total];
  if (rows.length === 0) {
    if (last === null) return null;
    return (
      <div className={cn(line, "text-[13px] font-semibold", className)}>
        <span>{lastLabel}</span>
        <span className={amount}>{euro(last, 2)}</span>
      </div>
    );
  }
  return (
    <dl aria-label="Order totals" className={cn("m-0 flex flex-col gap-1.5 text-[13px]", className)}>
      {rows.map(([label, value, minus]) => (
        <div key={label} className={line}>
          <dt className="text-muted-foreground">{label}</dt>
          <dd className={cn("m-0", amount)}>{minus ? `−${euro(value, 2)}` : euro(value, 2)}</dd>
        </div>
      ))}
      {last !== null && (
        <div className={cn(line, "border-t border-dashed border-input pt-1.5 font-semibold")}>
          <dt>{lastLabel}</dt>
          <dd className={cn("m-0", amount)}>{euro(last, 2)}</dd>
        </div>
      )}
    </dl>
  );
}

/** The status pill of an order (Orders list and detail), from the server's `stage` and `due`. */
export function orderStatus(o: Pick<OrderRow, "stage" | "due" | "picked_count" | "items_count">): { tone: Tone; label: string } {
  if (o.stage === "issue") return { tone: "bad", label: "Issue" };
  if (o.stage === "shipped") return { tone: "off", label: "Shipped" };
  if (o.stage === "packed") return { tone: "ok", label: "Packed" };
  if (o.due === "overdue") return { tone: "bad", label: "Overdue" };
  if (o.due === "today") return { tone: "warn", label: "Due today" };
  if (o.stage === "picking") return { tone: "info", label: `Picking ${o.picked_count}/${o.items_count}` };
  return { tone: "off", label: "To pack" };
}

export function OrderStatus({ order }: { order: Pick<OrderRow, "stage" | "due" | "picked_count" | "items_count"> }) {
  const { tone, label } = orderStatus(order);
  return <StatusPill tone={tone}>{label}</StatusPill>;
}

/** "in Ledger": the item of the collection the line was sold from, when it is still there. */
function InLedger({ item }: { item: OrderItem }) {
  const game = useShownGame();
  return item.item_pk !== null ? <>{" · "}<PlainLink to="/$game/inventory" params={{ game }} search={{ edit: item.item_pk }} className="print:hidden">in Ledger</PlainLink></> : null;
}

/** "expansion · condition · language" of a pick-list line. */
export const lineMeta = (it: OrderItem) => [it.expansion, it.condition, it.language].filter(Boolean).join(" · ");

/** Storage location chip in front of a pick-list line; "—" (no chip) when the item has none. */
function LocationChip({ location }: { location: string }) {
  const base = "flex-none min-w-16 px-1.5 py-0.5 text-center font-mono font-medium tabular-nums text-[11.5px]";
  return location
    ? <span className={cn(base, "rounded-sm bg-muted")}>{location}</span>
    : <span className={cn(base, "text-muted-foreground")}>—</span>;
}

/** The copies ticked on a pick list and the toggle of a line. With an order, the ticks start from its items' `picked`
 * and each toggle is saved (shown at once, undone with an error message if the save fails); without, they stay on
 * the page. */
export function usePicked(order?: Pick<OrderDetail, "id" | "items">) {
  const [picked, setPicked] = useState<Set<number>>(
    () => new Set(order ? order.items.filter((it) => it.picked).map((it) => it.id) : []),
  );
  const queryClient = useQueryClient();
  const notify = useNotify();
  function mark(id: number, on: boolean) {
    setPicked((prev) => {
      const next = new Set(prev);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });
  }
  function toggle(id: number, on: boolean) {
    mark(id, on);
    if (!order) return;
    savePicked(order.id, id, on).then(
      () => queryClient.invalidateQueries(), // the stage, the list and the sidebar counter follow the picks
      (err: Error) => {
        mark(id, !on);
        notify([{ level: "error", text: err.message }]);
      },
    );
  }
  return [picked, toggle] as const;
}

/** Copies on the order and copies ticked. */
export function pickedCopies(items: OrderItem[], picked: Set<number>) {
  return {
    copies: items.reduce((n, it) => n + it.quantity, 0),
    done: items.reduce((n, it) => n + (picked.has(it.id) ? it.quantity : 0), 0),
  };
}

/** The pick list (the order page and the Orders aside), in the backend's order (by location, then name): tick box;
 * location; quantity × name; expansion · condition · language; price. */
export function PickList({ items, picked, toggle, idPrefix = "pick" }: {
  items: OrderItem[]; picked: Set<number>; toggle: (id: number, on: boolean) => void; idPrefix?: string;
}) {
  if (items.length === 0) return <p className={EMPTY}>No items on this order.</p>;
  return (
    <ul className="m-0 flex list-none flex-col px-2 py-0">
      {items.map((it) => {
        const done = picked.has(it.id);
        const meta = lineMeta(it);
        const id = `${idPrefix}-${it.id}`;
        return (
          <li key={it.id}
            className="flex items-center gap-3 border-b border-line py-2 last:border-b-0 min-h-[44px] px-2">
            <Checkbox id={id} aria-label={`Picked ${it.name}`} className="flex-none"
              checked={done} onCheckedChange={(v) => toggle(it.id, v === true)} />
            <LocationChip location={it.location} />
            <span className="flex min-w-0 flex-1 flex-col gap-px">
              <span className={cn("font-medium text-[13px]", done && "text-muted-foreground line-through")}>
                <label htmlFor={id} className="cursor-pointer">
                  <span className="font-mono tabular-nums">{it.quantity}×</span> <span>{it.name}</span>
                </label>
                {it.foil && <FoilTag />}
              </span>
              {(meta || it.item_pk !== null) && (
                <span className="text-muted-foreground text-[11.5px]">
                  {meta}
                  <InLedger item={it} />
                </span>
              )}
            </span>
            <span className="flex-none font-mono tabular-nums text-[12.5px]">
              {it.price !== null ? euro(it.price, 2) : "—"}
            </span>
          </li>
        );
      })}
    </ul>
  );
}


const route = getRouteApi("/_app/$game/orders/$pk");

/** /orders/<pk> */
export default function OrderDetailPage() {
  const { pk } = route.useParams();
  const query = useQuery({ queryKey: ["order", pk], queryFn: () => getOrder(pk) });
  if (!query.data) return <PageState error={query.error} />;
  return <Order key={query.data.id} order={query.data} />;
}

const BACK_ICON = (
  <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
    <path d="m15 6-6 6 6 6" />
  </svg>
);

/** The inverted "Mark packed" button of the mockup (desktop). */
const INVERTED = "border-0 bg-foreground font-semibold text-background hover:bg-foreground/85 hover:text-background";

/** "Report a problem": a note on the order (shown on the page until cleared). */
function IssueDialog({ order, open, onOpenChange }: { order: OrderDetail; open: boolean; onOpenChange: (open: boolean) => void }) {
  const [note, setNote] = useState("");
  const report = useAction((text: string) => reportIssue(order.id, text), { navigates: true });
  function submit(e: FormEvent) {
    e.preventDefault();
    if (!note.trim()) return;
    report.mutate(note.trim(), { onSuccess: () => { setNote(""); onOpenChange(false); } });
  }
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent title="Report a problem" description={`Order #${order.code}: the note stays on the order until you clear it.`}>
        <form onSubmit={submit} className="m-0 flex flex-col gap-4">
          <Field label="What is wrong?" id="issue-note">
            <textarea id="issue-note" name="note" rows={3} value={note} onChange={(e) => setNote(e.target.value)} required
              placeholder="Card missing, damaged, buyer asked to cancel…"
              className="rounded-md border border-line-2 bg-background px-3 py-2 font-sans text-[13px] text-foreground focus-visible:outline-2 focus-visible:outline-ring" />
          </Field>
          <div className="flex justify-end gap-2">
            <DialogClose asChild><Button type="button" variant="ghost">Cancel</Button></DialogClose>
            <Button type="submit" variant="primary" disabled={report.isPending || !note.trim()}>Report problem</Button>
          </div>
        </form>
      </DialogContent>
    </Dialog>
  );
}

/** ledger/order_detail.html. */
function Order({ order }: { order: OrderDetail }) {
  const game = useShownGame();
  useDocumentTitle(`Order #${order.code}`);
  const [tracking, setTracking] = useState(order.tracking_code);
  const [picked, toggle] = usePicked(order);
  // Orders of both markets are marked shipped by the browser extension, on the market's order page.
  const extension = useExtension();
  const navigate = useNavigate();
  const notify = useNotify();
  const [shippingNow, setShipping] = useState(false);
  const [reporting, setReporting] = useState(false);
  const pack = useAction((force: boolean) => packOrder(order.id, force));
  const unpack = useAction(() => unpackOrder(order.id));
  const clearIssue = useAction(() => reportIssue(order.id, ""));
  const extensionReady = extension.available && extension.paired;
  const name = marketName(order.market);
  const required = order.via_cardtrader_zero || order.tracked;
  const { copies, done } = pickedCopies(order.items, picked);
  const canPack = order.can_ship && order.packed_at === null && order.stage !== "shipped";
  const canUnpack = order.packed_at !== null && order.stage !== "shipped";
  const where = [order.ship_city, order.ship_country_code].filter(Boolean).join(", ");
  const shipping = [
    order.shipping_method || "Shipping method n/a",
    order.tracked && "tracked",
    order.paid_at && `paid ${naturaltime(order.paid_at)}`,
    order.via_cardtrader_zero && "CardTrader Zero",
  ].filter(Boolean).join(" · ");

  function markPacked() {
    const all = done >= copies;
    if (!all && !window.confirm(`Only ${done} of ${copies} copies are picked. Mark the order packed anyway?`)) return;
    pack.mutate(!all);
  }

  function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    void ship();
  }

  async function ship() {
    if (!extensionReady) return;
    if (required && !tracking.trim()) {
      notify([{ level: "error", text: "Tracked orders need a tracking code before shipping." }]);
      return;
    }
    setShipping(true);
    const result = await extension.ship(
      { market: order.market, market_order_id: order.market_order_id, tracking_code: tracking.trim() },
      { navigates: true },
    );
    setShipping(false);
    if (result.ok) void navigate({ to: "/$game/orders", params: { game } });
  }

  const slip = (className: string) => (
    <Button asChild className={className}>
      <PlainLink to="/orders/print" search={{ ids: String(order.id) }} target="_blank" rel="noopener">Packing slip</PlainLink>
    </Button>
  );
  const status = (
    <span className="flex items-center gap-2">
      {order.packing_number && order.can_ship ? (
        <span className="rounded-sm bg-muted px-1.5 py-0.5 font-mono text-[11.5px] font-medium tabular-nums">
          Pack {order.packing_number}
        </span>
      ) : null}
      <OrderStatus order={order} />
    </span>
  );
  const back = (
    <PlainLink to="/$game/orders" params={{ game }} aria-label="Back to orders"
      className="flex w-fit flex-none items-center gap-1 text-[13px] text-muted-foreground no-underline hover:text-foreground">
      {BACK_ICON}
      Orders
    </PlainLink>
  );
  const report = (
    <Button type="button" variant="ghost" size="sm" className="self-start" onClick={() => setReporting(true)}>
      Report a problem
    </Button>
  );

  return (
    <>
      {back}

      {order.issue_note && (
        <Alert variant="error" className="flex flex-wrap items-center justify-between gap-3">
          <span><span className="font-semibold">Problem reported:</span> {order.issue_note}</span>
          <Button type="button" size="sm" variant="danger" disabled={clearIssue.isPending} onClick={() => clearIssue.mutate()}>
            Clear issue
          </Button>
        </Alert>
      )}

      <div className="grid grid-cols-[minmax(0,1fr)_minmax(300px,380px)] items-start gap-4 max-[899px]:grid-cols-1">
        <Card asChild className="gap-0 overflow-hidden p-0">
          <section aria-labelledby="order-title">
            <header className="flex flex-col gap-1.5 border-b border-line p-4">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <h1 id="order-title" className="m-0 font-mono font-semibold text-[16px]">
                  <span className="sr-only">Order</span> #{order.code}
                </h1>
                {status}
              </div>
              <span className="text-[13px]">
                {buyerOf(order)}
                {order.buyer_name && order.buyer_username && <span className="text-muted-foreground"> ({order.buyer_username})</span>}
                {where && ` · ${where}`}
              </span>
              <span className="flex flex-wrap items-center gap-1.5 text-[12.5px] text-muted-foreground">
                <MarketBadge market={order.market} />
                <span>
                  {marketName(order.market)} · {shipping}
                </span>
              </span>
            </header>

            <div className="flex items-center justify-between gap-3 px-4 pt-3 pb-1">
              <h2 className={PANEL_H2}>Pick list · by location</h2>
              <span className="font-mono text-xs text-muted-foreground tabular-nums">{done} / {copies} copies</span>
            </div>
            <PickList items={order.items} picked={picked} toggle={toggle} />

            <OrderTotals order={order} className="mt-2 border-t border-line px-4 py-3.5" />

            <div className="flex flex-col gap-2 px-4 pb-4">
              <div className="flex gap-2">
                {slip("min-h-10 flex-1 text-[13px]")}
                {canPack && (
                  <Button type="button" className={cn("min-h-10 flex-1 text-[13px]", INVERTED)} disabled={pack.isPending}
                    onClick={markPacked}>
                    Mark packed
                  </Button>
                )}
                {canUnpack && (
                  <Button type="button" className="min-h-10 flex-1 text-[13px]" disabled={unpack.isPending} onClick={() => unpack.mutate()}>
                    Unpack
                  </Button>
                )}
              </div>
              {report}
            </div>
          </section>
        </Card>

        <div className="flex flex-col gap-4">
          <Card asChild className="p-5">
            <section aria-labelledby="ship-to">
              <CardTitle id="ship-to">Ship to</CardTitle>
              {order.address_lines.length ? (
                <address className="m-0 text-base leading-[1.55] not-italic">
                  {order.address_lines.map((line, i) => (
                    <div key={i} className={i === 0 ? "font-semibold" : undefined}>{line}</div>
                  ))}
                </address>
              ) : (
                <p className={cn(HINT, "m-0")}>No shipping address on this order.</p>
              )}
              {order.ship_note && <div className={NOTE}>Note from buyer: {order.ship_note}</div>}
              <dl className={FACTS}>
                <div>
                  <dt>Contact</dt>
                  <dd>
                    {order.buyer_email && <a href={`mailto:${order.buyer_email}`}>{order.buyer_email}</a>}
                    {order.buyer_phone && <div>{order.buyer_phone}</div>}
                    {!order.buyer_email && !order.buyer_phone && "—"}
                  </dd>
                </div>
                <div>
                  <dt>Shipping method</dt>
                  <dd>
                    {order.shipping_method || "—"}
                    {order.max_shipping_days ? <div className={SUB}>up to {order.max_shipping_days} days</div> : null}
                  </dd>
                </div>
                <div>
                  <dt>Tracking</dt>
                  <dd className="font-mono">{order.tracking_code || "—"}</dd>
                </div>
              </dl>
            </section>
          </Card>

          <Card asChild className="p-5">
            <section aria-labelledby="ship-title">
              <CardTitle id="ship-title">Shipping</CardTitle>
              {order.can_ship ? (
                <>
                  <form method="post" className="m-0 flex flex-col gap-2.5" onSubmit={submit}>
                    <Field label={`Tracking code${required ? " (required)" : " (optional)"}`} id="id_tracking_code">
                      <Input type="text" name="tracking_code" id="id_tracking_code" maxLength={120} value={tracking}
                        onChange={(e) => setTracking(e.target.value)} />
                    </Field>
                    {/* The extension only marks shipped: there is no "save the code only" on the markets. */}
                    <Button type="submit" variant="primary" disabled={shippingNow || !extensionReady}
                      aria-describedby={extensionReady ? undefined : "ship-extension-hint"}>
                      {shippingNow ? "Marking as shipped…" : "Mark as shipped"}
                    </Button>
                  </form>
                  <p id="ship-extension-hint" className={cn(HINT, "m-0")}>
                    {extensionReady
                      ? `“Mark as shipped” asks the CardLedger extension to mark the order shipped on ${name} (with the tracking code), then moves it to Shipped. Keep ${name} signed in in this browser.`
                      : extension.available
                        ? `${name} orders are marked shipped by the CardLedger extension: pair it with your account (Account → Connected markets) to ship from here.`
                        : `${name} orders are marked shipped by the CardLedger browser extension: install it and pair it (Account → Connected markets) to ship from here.`}
                    {order.via_cardtrader_zero && " CardTrader Zero orders must have a tracking code before shipping."}
                  </p>
                </>
              ) : order.state === "hub_pending" ? (
                <p className={cn(HINT, "m-0")}>
                  Sold through CardTrader Zero: set this card aside. CardTrader will merge it into the weekly order to send to the hub.
                </p>
              ) : order.sent_at ? (
                <p className="m-0">
                  Shipped on {dateTime(order.sent_at)}
                  {order.tracking_code && (
                    <>
                      {" "}with tracking <span className="font-mono">{order.tracking_code}</span>
                    </>
                  )}
                  .
                </p>
              ) : (
                <p className={cn(HINT, "m-0")}>
                  This order is {order.state_label.toLowerCase()}: no shipping action available.
                </p>
              )}
            </section>
          </Card>
        </div>
      </div>

      <IssueDialog order={order} open={reporting} onOpenChange={setReporting} />
    </>
  );
}
