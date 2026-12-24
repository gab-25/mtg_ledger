import { useQuery } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { getRouteApi, useNavigate } from "@tanstack/react-router";
import { PlainLink } from "@/router/PlainLink";
import type { ColumnDef } from "@tanstack/react-table";
import { SHIPMENT_STATUSES, type ShipmentsSearch } from "@/router/schemas";
import { toParams, withFilter } from "@/router/search";
import { parseList } from "@/table/params";
import { getShipments, updateShipment, type Shipment, type ShipmentChanges, type Shipments, type ShipmentStatus } from "../api/shipments";
import { fieldErrors, useAction } from "../actions";
import DataTable, { TableFoot, type FilterSpec } from "../components/DataTable";
import Field from "../components/Field";
import { PageHead } from "../components/Header";
import MarketBadge, { marketName, type Market } from "../components/MarketBadge";
import PageState from "../components/PageState";
import Pager from "../components/Pager";
import StatusPill, { tabClass, type Tone } from "../components/StatusPill";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { NUM } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { dateLong, euro, intcomma, naturalday, pluralize } from "../format";
import { useDocumentTitle } from "../hooks/useDocumentTitle";
import { MARKETS } from "./MarketFilter";
import { useShownGame } from "../game";

/** The status of a parcel as the mockup's pill. */
const STATUS: Record<ShipmentStatus, { tone: Tone; label: string }> = {
  in_transit: { tone: "info", label: "On the way" },
  delivered: { tone: "ok", label: "Delivered" },
  late: { tone: "bad", label: "Late" },
  no_tracking: { tone: "warn", label: "No tracking" },
  returned: { tone: "off", label: "Returned" },
};

const DASH = "—";
const buyerOf = (s: Shipment) => s.buyer_name || s.buyer_username || DASH;
const where = (s: Shipment) => [s.ship_city, s.ship_country_code].filter(Boolean).join(", ");
const shippedAgo = (days: number | null) =>
  days === null ? DASH : days === 0 ? "today" : `${days} day${pluralize(days)} ago`;

function Pill({ status }: { status: ShipmentStatus }) {
  return <StatusPill tone={STATUS[status].tone}>{STATUS[status].label}</StatusPill>;
}

/**
 * Shipments (Shipments.dc.html): every parcel after it leaves, problems first. No tracking
 * provider yet: the status comes from the dates and what the seller marks (delivered, returned).
 */
export default function ShipmentsPage() {
  useDocumentTitle("Shipments");
  return <DesktopShipments />;
}

const SUBTITLE = "Every parcel and letter after it leaves the shop, with problems first.";

const route = getRouteApi("/_app/$game/shipments");
/** Where the page's links start from: `to="."` is the Shipments with another query. */
const FROM = "/$game/shipments";

function DesktopShipments() {
  const search = route.useSearch();
  const navigate = useNavigate({ from: FROM });
  const selected = search.shipment ?? null;
  const markets = parseList(search.market);
  const market = markets.length === 1 ? (markets[0] as Market) : ""; // per-market figures only for exactly one market
  const { shipment: _shipment, ...filters } = search;
  const params = toParams(filters);
  const query = useQuery({
    queryKey: ["shipments", params.toString()], queryFn: () => getShipments(params),
    placeholderData: (prev) => prev,
  });
  if (!query.data) return <PageState error={query.error} />;
  const data = query.data;
  const shipment = data.results.find((s) => s.id === selected) ?? null;
  const select = (id: number) => void navigate({ to: ".", search: (prev) => ({ ...prev, shipment: id }), replace: true });

  return (
    <>
      <PageHead
        title="Shipments"
        meta={<span className="font-sans text-[13px]">{SUBTITLE}</span>}
      />
      <Kpis data={data} market={market} />

      <nav className="flex flex-wrap gap-1 border-b border-line" aria-label="Shipment status">
        {data.tabs.map((t) => (
          <PlainLink
            key={t.key}
            from={FROM}
            to="."
            search={withFilter<ShipmentsSearch>({ tab: t.key, shipment: undefined })(search)}
            current={t.key === data.tab ? "true" : false}
            className={cn(tabClass(t.key === data.tab), "flex-none whitespace-nowrap")}
          >
            {t.label}{" "}
            <span
              {...(t.key === "problems" && t.count ? { "data-variant": "error" } : {})}
              className="font-mono text-[11px] text-muted-foreground tabular-nums data-[variant=error]:text-danger"
            >
              {intcomma(t.count)}
            </span>
          </PlainLink>
        ))}
      </nav>

      <div className="flex flex-wrap items-start gap-4">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-3">
          <section aria-label="Shipments" className="overflow-auto rounded-lg border border-line bg-card">
            <DataTable className="min-w-[780px] text-[13px] [&_td:not([colspan])]:py-2.5" framed={false} columns={columns} data={data.results} getRowId={(s) => String(s.id)}
              empty="No shipments here."
              rowProps={(s) => ({
                "aria-selected": s.id === selected,
                className: "cursor-pointer aria-selected:bg-brand-bg aria-selected:shadow-[inset_3px_0_0_var(--color-primary)]",
                onClick: () => select(s.id),
              })} />
          </section>
          <TableFoot>
            <span>Showing {intcomma(data.results.length)} of {intcomma(data.count)}</span>
            <Pager page={data.page} numPages={data.num_pages} />
          </TableFoot>
        </div>
        <aside aria-label="Shipment detail" className="flex min-w-0 flex-[1_1_300px] flex-col overflow-hidden rounded-lg border border-line bg-card">
          {shipment ? (
            <ShipmentDetail key={shipment.id} shipment={shipment} />
          ) : (
            <p className="m-0 px-5 py-10 text-center text-[13px] text-muted-foreground">Select a shipment to see its detail.</p>
          )}
        </aside>
      </div>
    </>
  );
}

/** The KPI strip: label, number, and a coloured line under it. */
function Kpis({ data, market }: { data: Shipments; market: Market | "" }) {
  const k = data.kpis;
  const byMarket = (market ? [market] : MARKETS)
    .map((m) => `${intcomma(k.in_transit_by_market[m] ?? 0)} ${marketName(m)}`)
    .join(" · ");
  return (
    <section aria-label="Shipment figures" className="grid grid-cols-2 gap-px overflow-hidden rounded-lg border border-line bg-line min-[1000px]:grid-cols-4">
      <Kpi label="In transit" value={intcomma(k.in_transit)} sub={byMarket} />
      <Kpi label="Delivered · 30d" value={intcomma(k.delivered_30d)}
        sub={k.on_time_pct !== null ? `${k.on_time_pct}% on time` : DASH} tone={k.on_time_pct !== null ? "ok" : undefined} />
      <Kpi label="Problems" value={intcomma(k.problems)}
        sub={k.value_at_risk !== null ? `${euro(k.value_at_risk, 0)} at risk` : DASH} tone={k.problems > 0 ? "bad" : undefined} />
      <Kpi label="Postage · 30d" value={k.postage_30d !== null ? euro(k.postage_30d, 0) : DASH}
        sub={k.postage_per_order !== null ? `${euro(k.postage_per_order, 2)} per order` : DASH} />
    </section>
  );
}

function Kpi({ label, value, sub, tone }: { label: string; value: string; sub: string; tone?: "ok" | "bad" }) {
  return (
    <div className="flex flex-col gap-1 bg-card px-4 py-3.5">
      <span className="text-[11px] font-semibold tracking-[.05em] text-muted-foreground uppercase">{label}</span>
      <span className="font-mono text-xl font-medium tabular-nums">{value}</span>
      <span data-tone={tone} className={cn("text-xs text-muted-foreground", tone === "ok" && "text-ok", tone === "bad" && "text-danger")}>
        {sub}
      </span>
    </div>
  );
}

const STATUS_FILTER: FilterSpec = {
  kind: "enum", param: "status", label: "Status",
  options: SHIPMENT_STATUSES.map((value) => ({ value, label: STATUS[value].label })),
};
const MARKET_FILTER: FilterSpec = {
  kind: "enum", param: "market", label: "Market", options: MARKETS.map((value) => ({ value, label: marketName(value) })),
};

const columns: ColumnDef<Shipment>[] = [
  {
    id: "code", header: "Order", meta: { sort: "code", filters: [{ kind: "text", param: "code", label: "Order" }], className: "whitespace-nowrap" },
    cell: ({ row: { original: s } }) => <OrderLink shipment={s} />,
  },
  { id: "market", header: "Market", meta: { sort: "market", filters: [MARKET_FILTER] }, cell: ({ row: { original: s } }) => <MarketBadge market={s.market} /> },
  {
    id: "buyer", header: "Buyer", meta: { sort: "buyer", filters: [{ kind: "text", param: "buyer", label: "Buyer" }], className: "whitespace-nowrap" },
    cell: ({ row: { original: s } }) => (
      <>
        {buyerOf(s)}
        {s.ship_country_code && <span className="ml-1.5 text-[11.5px] text-muted-foreground">{s.ship_country_code}</span>}
      </>
    ),
  },
  {
    id: "carrier", header: "Carrier & tracking", meta: { filters: [{ kind: "text", param: "carrier", label: "Carrier & tracking" }], className: "text-[12.5px] whitespace-nowrap" },
    cell: ({ row: { original: s } }) => (
      <>
        {s.carrier || s.shipping_method || DASH}
        <br />
        <span className="font-mono text-[11.5px] text-muted-foreground">{s.tracking_code || "No tracking"}</span>
      </>
    ),
  },
  {
    id: "shipped", header: "Shipped", meta: { sort: "shipped", filters: [{ kind: "dates", param: "shipped", label: "Shipped" }], className: "text-[12.5px] whitespace-nowrap text-text-3" },
    cell: ({ row: { original: s } }) => shippedAgo(s.days_since_shipped),
  },
  {
    id: "value", header: "Value", meta: { sort: "value", filters: [{ kind: "range", param: "value", label: "Value" }], align: "right", className: NUM },
    cell: ({ row: { original: s } }) => (s.total !== null ? euro(s.total, 2) : DASH),
  },
  {
    id: "expected", header: "Expected by", meta: { sort: "expected", filters: [{ kind: "dates", param: "expected", label: "Expected by" }], className: "text-[12.5px] whitespace-nowrap" },
    cell: ({ row: { original: s } }) => (s.expected_by ? naturalday(s.expected_by, "M j") : DASH),
  },
  { id: "status", header: "Status", meta: { filters: [STATUS_FILTER] }, cell: ({ row: { original: s } }) => <Pill status={s.status} /> },
];

function OrderLink({ shipment: s }: { shipment: Shipment }) {
  const game = useShownGame();
  return (
    <PlainLink to="/$game/orders/$pk" params={{ game, pk: s.order_id }} className="font-mono font-medium text-foreground no-underline hover:text-brand"
      onClick={(e) => e.stopPropagation()}>
      #{s.order_code}
    </PlainLink>
  );
}

type Step = { title: string; when: string; dot: "done" | "bad" | "pending" };

/** The timeline from the dates known without a tracking provider. */
function steps(s: Shipment): Step[] {
  const list: Step[] = [{ title: "Shipped", when: s.shipped_at ? dateLong(s.shipped_at) : "date not known", dot: "done" }];
  const arrived = s.status === "delivered" || s.status === "returned";
  if (s.expected_by) {
    const late = s.status === "late" || (s.status === "no_tracking" && !arrived && new Date(s.expected_by) < new Date());
    list.push({ title: late ? "Expected by (past)" : "Expected by", when: dateLong(s.expected_by), dot: late ? "bad" : arrived ? "done" : "pending" });
  }
  if (s.status === "returned") list.push({ title: "Returned", when: s.returned_at ? dateLong(s.returned_at) : "date not known", dot: "bad" });
  else if (s.status === "delivered") list.push({ title: "Delivered", when: s.delivered_at ? dateLong(s.delivered_at) : "date not known", dot: "done" });
  else list.push({ title: "Delivered", when: "pending", dot: "pending" });
  return list;
}

const DOT: Record<Step["dot"], string> = { done: "bg-primary", bad: "bg-danger", pending: "bg-line" };

/** The aside: header, timeline, editable carrier/tracking/postage/note and the actions. */
function ShipmentDetail({ shipment: s }: { shipment: Shipment }) {
  const game = useShownGame();
  const [carrier, setCarrier] = useState(s.carrier);
  const [tracking, setTracking] = useState(s.tracking_code);
  const [postage, setPostage] = useState(s.postage_cost ?? "");
  const [note, setNote] = useState(s.note);
  const save = useAction((changes: ShipmentChanges) => updateShipment(s.id, changes));
  const mark = useAction((changes: ShipmentChanges) => updateShipment(s.id, changes));
  const line = [s.shipping_method, s.carrier].filter(Boolean).join(" · ");

  function submit(e: FormEvent) {
    e.preventDefault();
    const changes: ShipmentChanges = { carrier: carrier.trim(), tracking_code: tracking.trim(), note: note.trim() };
    // The cost is sent only when changed (a blank one is never recorded over nothing).
    if (postage.trim() !== (s.postage_cost ?? "")) changes.postage_cost = postage.trim();
    save.mutate(changes);
  }

  return (
    <>
      <div className="flex flex-col gap-1.5 border-b border-line p-4">
        <div className="flex items-baseline justify-between gap-2">
          <h2 className="m-0 font-mono text-base font-semibold">
            <PlainLink to="/$game/orders/$pk" params={{ game, pk: s.order_id }} className="text-foreground no-underline hover:text-brand">
              <span className="sr-only">Order</span> #{s.order_code}
            </PlainLink>
          </h2>
          <Pill status={s.status} />
        </div>
        <span className="flex items-center gap-1.5 text-[13px]">
          <MarketBadge market={s.market} />
          <span>{buyerOf(s)}{where(s) && ` · ${where(s)}`}</span>
        </span>
        <span className="text-[12.5px] text-muted-foreground">
          {line && `${line} · `}
          {s.tracking_code ? <span className="font-mono">{s.tracking_code}</span> : "No tracking"}
        </span>
      </div>

      <ol aria-label="Timeline" className="m-0 flex list-none flex-col px-4 pt-3.5 pb-0">
        {steps(s).map((step, i, all) => (
          <li key={step.title} className="flex gap-3" data-state={step.dot}>
            <div className="flex flex-col items-center">
              <span className={cn("mt-1 size-2.5 flex-none rounded-full", DOT[step.dot])} aria-hidden="true" />
              {i < all.length - 1 && <span className="w-0.5 flex-1 bg-line" aria-hidden="true" />}
            </div>
            <div className="flex flex-col gap-0.5 pb-4">
              <span className={cn("text-[13px] font-medium", step.dot === "bad" && "text-danger")}>{step.title}</span>
              <span className="text-xs text-muted-foreground">{step.when}</span>
            </div>
          </li>
        ))}
      </ol>

      <form onSubmit={submit} className="flex flex-col gap-3 border-t border-line p-4" aria-label="Shipment details">
        <Field label="Carrier" id={`carrier-${s.id}`} errors={fieldErrors(save.error, "carrier")}>
          <Input id={`carrier-${s.id}`} value={carrier} onChange={(e) => setCarrier(e.target.value)} />
        </Field>
        <Field label="Tracking code" id={`tracking-${s.id}`} errors={fieldErrors(save.error, "tracking_code")}>
          <Input id={`tracking-${s.id}`} value={tracking} onChange={(e) => setTracking(e.target.value)} className="font-mono" />
        </Field>
        <Field label="Postage cost (€)" id={`postage-${s.id}`} errors={fieldErrors(save.error, "postage_cost")}>
          <Input id={`postage-${s.id}`} inputMode="decimal" value={postage} onChange={(e) => setPostage(e.target.value)} placeholder="0.00" />
        </Field>
        <Field label="Note" id={`note-${s.id}`} errors={fieldErrors(save.error, "note")}>
          <Input id={`note-${s.id}`} value={note} onChange={(e) => setNote(e.target.value)} />
        </Field>
        <Button type="submit" variant="raised" disabled={save.isPending}>Save</Button>
      </form>

      <div className="flex flex-wrap gap-2 px-4 pb-4">
        {s.status !== "delivered" && s.status !== "returned" && (
          <Button variant="primary" className="min-h-10 flex-1 text-[13px]" disabled={mark.isPending}
            onClick={() => { if (window.confirm(`Mark order #${s.order_code} as delivered?`)) mark.mutate({ delivered: true }); }}>
            Mark delivered
          </Button>
        )}
        {s.status === "delivered" && (
          // Marked delivered by mistake (or too early): back in transit.
          <Button className="min-h-10 flex-1 text-[13px]" disabled={mark.isPending} onClick={() => mark.mutate({ delivered: false })}>
            Mark not delivered
          </Button>
        )}
        {s.status !== "returned" && (
          <Button className="min-h-10 flex-1 text-[13px]" disabled={mark.isPending} onClick={() => mark.mutate({ returned: true })}>
            Mark returned
          </Button>
        )}
        {s.buyer_email && (
          <Button asChild className="min-h-10 flex-1 text-[13px]">
            <a href={`mailto:${s.buyer_email}?subject=${encodeURIComponent(`Order #${s.order_code}`)}`}>Email buyer</a>
          </Button>
        )}
      </div>
    </>
  );
}
