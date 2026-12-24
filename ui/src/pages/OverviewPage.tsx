import { useQuery } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { useState } from "react";
import { useNavigate, useRouter, useSearch, type ToOptions } from "@tanstack/react-router";
import { HrefLink } from "@/router/HrefLink";
import { DEFAULT_PERIOD, overviewSearch } from "@/router/schemas";
import { withFilter } from "@/router/search";
import { getCollection, type Collection } from "../api/collection";
import { useGames } from "../api/games";
import { getOrders, type Orders } from "../api/orders";
import { getOverview, type Overview, type OverviewAlert, type Period } from "../api/overview";
import { getListings, type Listings } from "../api/sale";
import PageState from "../components/PageState";
import { useGame } from "../game";
import { TIME_ZONE, euro, intcomma, naturaltime, pluralize } from "../format";
import { useDocumentTitle } from "../hooks/useDocumentTitle";
import MarketFilter, { useMarketParam } from "./MarketFilter";
import { RadioChip, RadioGroup } from "@/components/ui/radio-group";
import { EMPTY } from "@/lib/styles";
import { cn } from "@/lib/utils";

/** The same query (key and params) as the unfiltered Collection, Shipments and For sale pages: their caches are shared. */
const NO_FILTERS = new URLSearchParams();

const CARD = "rounded-lg border border-line bg-card";
const H2 = "m-0 text-sm font-semibold";

type KpiTone = "ok" | "danger" | "warn";
type Tone = OverviewAlert["tone"];

const MINUS = "−";

/** The periods of the sales figures, as the period group names them; 30d is the default (no `?period=`). */
const PERIODS: { value: Period; label: string; kpi: string; previous: string }[] = [
  { value: "7d", label: "7D", kpi: "7d", previous: "previous 7d" },
  { value: "30d", label: "30D", kpi: "30d", previous: "previous 30d" },
  { value: "qtd", label: "QTD", kpi: "QTD", previous: "previous period" },
  { value: "ytd", label: "YTD", kpi: "YTD", previous: "previous period" },
];
/** The period in the URL (`?period=7d|30d|qtd|ytd`), the default for none or an unknown value. */
function usePeriod(): Period {
  return overviewSearch.parse(useSearch({ strict: false })).period;
}

/** A change in percentage points, "▲ +0.6 pt" / "▼ −0.6 pt". */
function points(delta: number): string {
  return `${delta < 0 ? `▼ ${MINUS}` : "▲ +"}${Math.abs(delta).toFixed(1)} pt`;
}

/** "Monday 23 November" (today, Europe/Rome). */
const today = () => new Intl.DateTimeFormat("en-GB", { weekday: "long", day: "numeric", month: "long", timeZone: TIME_ZONE }).format(new Date());

/** "+12.3" / "-4.0" → ▲/▼ with a true minus sign. */
function arrow(pct: number, text = pct.toFixed(1)): string {
  const abs = text.replace(/^[-+]/, "");
  return pct < 0 ? `▼ ${MINUS}${abs}%` : `▲ +${abs}%`;
}

/** The change of revenue against the previous 30 days, null when there is nothing to compare with. */
function revenueDelta(current: string | null, previous: string | null): number | null {
  const prev = Number(previous ?? 0);
  if (!prev) return null;
  return ((Number(current ?? 0) - prev) / prev) * 100;
}

/** ISO 8601 week number of a "YYYY-MM-DD" date. */
function isoWeek(ymd: string): number {
  const d = new Date(`${ymd.slice(0, 10)}T00:00:00Z`);
  d.setUTCDate(d.getUTCDate() + 3 - ((d.getUTCDay() + 6) % 7)); // the Thursday of the week
  const jan4 = new Date(Date.UTC(d.getUTCFullYear(), 0, 4));
  return 1 + Math.round(((d.getTime() - jan4.getTime()) / 86400000 - 3 + ((jan4.getUTCDay() + 6) % 7)) / 7);
}

function Kpi({ label, value, sub, tone }: { label: string; value: ReactNode; sub: ReactNode; tone?: KpiTone }) {
  return (
    <div className={cn(CARD, "flex min-w-0 flex-col gap-1.5 rounded-lg p-4")}>
      <span className="font-semibold tracking-[.05em] text-muted-foreground uppercase text-[11px]">{label}</span>
      <span className="font-mono font-medium tracking-[-.01em] tabular-nums text-[26px]">{value}</span>
      <span
        data-tone={tone}
        className={cn(
          "text-muted-foreground text-xs",
          tone === "ok" && "text-ok",
          tone === "danger" && "text-danger",
          tone === "warn" && "text-warn",
        )}
      >
        {sub}
      </span>
    </div>
  );
}

/** The dot of an alert by its tone; any other tone (off) is grey. */
const DOT: Record<string, string> = { warn: "bg-warn", danger: "bg-danger", bad: "bg-danger", ok: "bg-ok", info: "bg-brand" };

/** The call to action of a server alert, from its kind. */
function ctaOf(kind: string): string {
  if (/pack|ship/.test(kind)) return "Pick & pack";
  if (/below/.test(kind)) return "Review";
  if (/not_listed|unlisted/.test(kind)) return "List all";
  if (/stale/.test(kind)) return "See stock";
  if (/location/.test(kind)) return "Locations";
  if (/publish/.test(kind)) return "Review";
  return "Open";
}

/** A "Needs attention" row: the whole row is the link (with its call to action). */
function Attention({ href, title, sub, cta, tone }: { href: string; title: string; sub: string; cta: string; tone: Tone }) {
  return (
    <li className="border-b border-line last:border-b-0">
      <HrefLink href={href} className="group flex min-h-11 items-center gap-3 text-foreground no-underline hover:text-foreground py-2.5">
        <span
          aria-hidden="true"
          data-tone={tone}
          className={cn("size-2 flex-none rounded-full", DOT[tone] ?? "bg-line-hover")}
        />
        <span className="flex min-w-0 flex-grow flex-col gap-0.5">
          <span className="font-medium text-[13px]">{title}</span>
          <span className="text-xs text-muted-foreground">{sub}</span>
        </span>
        <span className="text-[12.5px] font-medium whitespace-nowrap text-brand group-hover:underline">{cta}</span>
      </HrefLink>
    </li>
  );
}

/**
 * 12 weekly bars scaled to the best week, stacked Singles / Sealed when the server splits them. Hovering (or focusing) a week shows its figures.
 */
function RevenueChart({ weeks }: { weeks: Overview["revenue_weeks"] }) {
  const [active, setActive] = useState<number | null>(null);
  const totals = weeks.map((w) => Number(w.total));
  const max = Math.max(0, ...totals);
  const split = weeks.length > 0 && weeks.every((w) => w.singles !== undefined && w.sealed !== undefined);
  const labels = weeks.map((w) => `W${isoWeek(w.week_start)}`);
  const summary = weeks.length
    ? `Weekly revenue${split ? ", singles and sealed" : ""}, last ${weeks.length} weeks (${labels[0]}–${labels[labels.length - 1]}), between ${euro(Math.min(...totals), 0)} and ${euro(max, 0)}`
    : "No weekly revenue yet";
  const tip = active === null ? null : weeks[active];
  return (
    <section aria-labelledby="overview-revenue" className={cn(CARD, "flex min-w-0 flex-col flex-[2_1_560px] gap-3 px-4 pt-4 pb-3")}>
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h2 id="overview-revenue" className={H2}>Revenue by week</h2>
        {split && (
          <div role="group" aria-label="Legend" className="flex gap-3.5 text-xs text-text-3">
            <span className="flex items-center gap-1.5"><span aria-hidden="true" className="size-2.5 rounded-[2px] bg-primary" />Singles</span>
            <span className="flex items-center gap-1.5"><span aria-hidden="true" className="size-2.5 rounded-[2px] bg-chart-2" />Sealed</span>
          </div>
        )}
      </div>
      <div className="relative">
        <div role="img" aria-label={summary} onPointerLeave={() => setActive(null)}
          className="flex items-end border-b border-line h-[200px] gap-2.5 pt-2">
          {weeks.map((w, i) => {
            const total = totals[i];
            const singles = split ? Number(w.singles) : total;
            const sealed = split ? Number(w.sealed) : 0;
            const sum = singles + sealed || 1;
            return (
              <div
                key={w.week_start}
                data-week={w.week_start}
                onPointerEnter={() => setActive(i)}
                className={cn(
                  "flex h-full flex-[1_1_0] flex-col justify-end gap-0.5 rounded-t-[3px]",
                  active === i && "opacity-80",
                )}
                style={{ height: max ? `${(total / max) * 100}%` : 0 }}
              >
                {sealed > 0 && (
                  <div data-segment="sealed" className="rounded-t-[3px] bg-chart-2" style={{ height: `${(sealed / sum) * 100}%` }} />
                )}
                {singles > 0 && (
                  <div data-segment="singles" className={cn("bg-primary", !sealed && "rounded-t-[3px]")} style={{ height: `${(singles / sum) * 100}%` }} />
                )}
              </div>
            );
          })}
        </div>
        {tip && active !== null && (
          <div
            role="status"
            className={cn(
              "pointer-events-none absolute top-0 z-10 flex flex-col gap-0.5 rounded-md border border-line bg-popover px-2.5 py-1.5 text-xs whitespace-nowrap shadow-md",
              active >= weeks.length / 2 && "-translate-x-full",
            )}
            style={{ left: `${((active + (active >= weeks.length / 2 ? 0 : 1)) / weeks.length) * 100}%` }}
          >
            <span className="font-medium">{labels[active]} · {euro(tip.total, 0)}</span>
            {split && <span className="text-muted-foreground">Singles {euro(tip.singles!, 0)} · Sealed {euro(tip.sealed!, 0)}</span>}
          </div>
        )}
      </div>
      <div aria-hidden="true" className="flex justify-between gap-2.5 font-mono text-[10.5px] text-muted-foreground">
        {labels.map((label, i) => (
          <span key={weeks[i].week_start} className="flex-[1_1_0] text-center">
            {label}
          </span>
        ))}
      </div>
      {split && (
        <table className="sr-only">
          <caption>Revenue by week</caption>
          <thead><tr><th scope="col">Week</th><th scope="col">Singles</th><th scope="col">Sealed</th><th scope="col">Total</th></tr></thead>
          <tbody>
            {weeks.map((w, i) => (
              <tr key={w.week_start}><th scope="row">{labels[i]}</th><td>{euro(w.singles!, 0)}</td><td>{euro(w.sealed!, 0)}</td><td>{euro(w.total, 0)}</td></tr>
            ))}
          </tbody>
        </table>
      )}
      <span className="text-xs text-muted-foreground">Shipped orders, by week starting Monday.</span>
    </section>
  );
}

/** "Value on sale by set": the game's sets worth most on sale at the user's listing prices, as the server ranks them,
 * with a bar each. */
function StockBySet({ sets }: { sets: Overview["stock_by_set"] }) {
  const max = Math.max(0, ...sets.map((s) => Number(s.value)));
  return (
    <section aria-labelledby="overview-sets" className={cn(CARD, "flex min-w-0 flex-col gap-3.5 p-4 flex-[1_1_320px]")}>
      <h2 id="overview-sets" className={H2}>Value on sale by set</h2>
      {sets.length ? (
        <ul className="m-0 flex list-none flex-col gap-3.5 p-0">
          {sets.map((g) => (
            <li key={g.code} className="flex flex-col gap-1.5">
              <div className="flex justify-between gap-3 text-[13px]">
                <span className="min-w-0 truncate" title={g.code}>{g.name}</span>
                <span className="font-mono tabular-nums">{euro(g.value, 0)}</span>
              </div>
              <div aria-hidden="true" className="h-2 rounded-full bg-muted">
                <div className="h-full rounded-full bg-primary" style={{ width: max ? `${(Number(g.value) / max) * 100}%` : 0 }} />
              </div>
            </li>
          ))}
        </ul>
      ) : (
        <p className={EMPTY}>Nothing on sale yet.</p>
      )}
      <span className="mt-auto text-xs text-muted-foreground">At your listing prices.</span>
    </section>
  );
}

/** The 7D / 30D / QTD / YTD group, kept in `?period=` (none for 30D). On the phone it spans the width. */
function PeriodGroup() {
  const period = usePeriod();
  const navigate = useNavigate();
  const item = "min-h-[30px] min-w-0 rounded-[5px] border-0 bg-transparent px-3 text-[12.5px] font-normal text-text-3 data-[state=checked]:bg-card data-[state=checked]:font-semibold data-[state=checked]:text-foreground data-[state=checked]:shadow-[0_0_0_1px_var(--color-line)]";
  return (
    <RadioGroup aria-label="Period" value={period}
      onValueChange={(v) => void navigate({ to: ".", search: withFilter<Record<string, unknown>>({ period: v === DEFAULT_PERIOD ? undefined : (v as Period) }) })}
      className="flex gap-0.5 rounded-md border border-line bg-muted p-[3px]">
      {PERIODS.map((p) => (
        <RadioChip key={p.value} value={p.value} className={item}>{p.label}</RadioChip>
      ))}
    </RadioGroup>
  );
}

/** The "Needs attention" rows built here from the counters, for a backend that sends no `alerts`. */
function clientAlerts(
  game: string, link: (to: ToOptions) => string, collection?: Collection, listings?: Listings, orders?: Orders,
): ReactNode[] {
  if (!collection || !listings || !orders) return [];
  const stock = collection.stats;
  const sale = listings.stats;
  const shipping = orders.stats;
  const synced = orders.orders_synced_at;
  // The default tab of the orders is "to ship", sorted by pack number: its oldest payment is the most urgent.
  const paid = orders.tab === "to_ship" ? orders.results.map((o) => o.paid_at).filter((p): p is string => !!p).sort() : [];
  const alerts: ReactNode[] = [];
  if (shipping.to_ship) {
    const sub = [
      `${intcomma(shipping.items_to_ship)} card${pluralize(shipping.items_to_ship)} to pick`,
      paid.length ? `oldest paid ${naturaltime(paid[0])}` : synced ? `synced ${naturaltime(synced)}` : "orders never synced",
    ];
    alerts.push(
      <Attention
        key="ship" href={link({ to: "/$game/shipments", params: { game } })} tone="warn" cta="Pick & pack"
        title={`${intcomma(shipping.to_ship)} order${pluralize(shipping.to_ship)} to pack`}
        sub={sub.join(", ")}
      />,
    );
  }
  if (stock.below_market) {
    alerts.push(
      <Attention
        key="below" href={link({ to: "/$game/sale", params: { game }, search: { below_market: "1" } })} tone="danger" cta="Review"
        title={`${intcomma(stock.below_market)} listing${pluralize(stock.below_market)} below market`}
        sub="Priced under their market price"
      />,
    );
  }
  if (sale.to_publish) {
    alerts.push(
      <Attention
        key="publish" href={link({ to: "/$game/sale", params: { game }, search: { status: "to_publish" } })} tone="warn" cta="Review"
        title={`${intcomma(sale.to_publish)} listing${pluralize(sale.to_publish)} to publish`}
        sub="Changes not on the markets yet: the next extension sync publishes them"
      />,
    );
  }
  if (stock.not_listed) {
    alerts.push(
      <Attention
        key="unlisted" href={link({ to: "/$game/inventory", params: { game }, search: { view: "not_listed" } })} tone="off" cta="List all"
        title={`${intcomma(stock.not_listed)} SKU${pluralize(stock.not_listed)} not listed`}
        sub="In stock, not for sale on any market"
      />,
    );
  }
  if (stock.stale) {
    alerts.push(
      <Attention
        key="stale" href={link({ to: "/$game/inventory", params: { game }, search: { view: "stale" } })} tone="off" cta="See stock"
        title={`${intcomma(stock.stale)} SKU${pluralize(stock.stale)} stale over 90 days`}
        sub="Added over 90 days ago; consider a bulk discount"
      />,
    );
  }
  return alerts;
}

/**
 * The dashboard: sales of the period (of the game chosen in the layout, one market or all), value on sale by set, and what is
 * waiting. Market and period are in the URL (`?market=`, `?period=`).
 */
export default function OverviewPage() {
  useDocumentTitle("Overview");
  const game = useGame();
  const period = usePeriod();
  const market = useMarketParam();
  const router = useRouter();
  /** The href of a route (canonical: the route's search middlewares apply), for the rows built here. */
  const link = (to: ToOptions) => router.buildLocation(to).href;
  const { data: games } = useGames();
  const overview = useQuery({
    queryKey: ["overview", game, period, market],
    queryFn: () => getOverview(game, { period: period === DEFAULT_PERIOD ? "" : period, market }),
  });
  const data = overview.data;
  // Only an older backend needs the counters: for the "Needs attention" rows (no `alerts`) and the stock value tile
  // (no `sell_through`).
  const counters = !!data && (data.alerts === undefined || data.sell_through === undefined);
  const collection = useQuery({
    queryKey: ["collection", game, NO_FILTERS.toString()], queryFn: () => getCollection(game, NO_FILTERS), enabled: counters,
  });
  const listings = useQuery({ queryKey: ["listings", game, ""], queryFn: () => getListings(game, new URLSearchParams()), enabled: counters && !data?.alerts });
  const orders = useQuery({ queryKey: ["orders", ""], queryFn: () => getOrders(new URLSearchParams()), enabled: counters && !data?.alerts });

  const waiting = counters && (!collection.data || (!data?.alerts && (!listings.data || !orders.data)));
  if (!data || waiting) {
    return <PageState error={overview.error ?? collection.error ?? listings.error ?? orders.error} />;
  }
  const gameName = games?.find((g) => g.slug === game)?.name ?? game;
  const periodInfo = PERIODS.find((p) => p.value === period)!;

  const revenue = data.revenue !== undefined ? data.revenue : data.revenue_30d;
  const revenuePrev = data.revenue_prev !== undefined ? data.revenue_prev : data.revenue_prev_30d;
  const profit = data.gross_profit !== undefined ? data.gross_profit : data.gross_profit_30d;
  const orderCount = data.orders ?? data.orders_30d;
  const basket = data.avg_basket !== undefined ? data.avg_basket : data.avg_basket_30d;
  const delta = revenueDelta(revenue, revenuePrev);
  // The server's margin: gross profit / net sales, on the same lines (an older backend sends none).
  const margin = data.gross_margin_pct != null ? Number(data.gross_margin_pct) : null;
  const sellThrough = data.sell_through;
  const sellDelta = sellThrough != null && data.sell_through_prev != null ? Number(sellThrough) - Number(data.sell_through_prev) : null;

  const alerts = data.alerts
    ? data.alerts.map((a, i) => <Attention key={`${a.kind}-${i}`} href={a.href} tone={a.tone} cta={ctaOf(a.kind)} title={a.title} sub={a.sub} />)
    : clientAlerts(game, link, collection.data, listings.data, orders.data);

  const stock = collection.data?.stats;

  return (
    <>
        <header className="flex flex-wrap items-end justify-between gap-3">
          <div className="flex flex-col gap-1">
            <h1 className="m-0 text-[22px] font-semibold tracking-[-.01em]">Overview</h1>
            <span className="text-[13px] text-muted-foreground"><span>{today()} · </span>{gameName} · EUR</span>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <MarketFilter />
            <PeriodGroup />
          </div>
        </header>

      <section aria-label="Key figures" className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-3">
        <Kpi
          label={`Revenue · ${periodInfo.kpi}`}
          value={euro(revenue ?? 0, 0)}
          tone={delta === null ? undefined : delta < 0 ? "danger" : "ok"}
          sub={delta === null ? "nothing to compare with" : `${arrow(delta)} vs ${periodInfo.previous}`}
        />
        <Kpi
          label="Gross profit" value={profit === null ? "—" : euro(profit, 0)}
          sub={profit === null ? "no sales" : margin === null ? "no net sales" : `${margin.toFixed(1)}% margin`}
        />
        <Kpi
          label="Orders" value={intcomma(orderCount)}
          sub={basket === null ? "no orders" : `avg. basket ${euro(basket, 2)}`}
        />
        {sellThrough !== undefined ? (
          <Kpi
            label="Sell-through" value={sellThrough === null ? "—" : `${Number(sellThrough).toFixed(1)}%`}
            tone={sellDelta === null || sellDelta === 0 ? undefined : sellDelta < 0 ? "danger" : "ok"}
            sub={sellThrough === null ? "no stock in the period" : sellDelta === null ? "of the stock available"
              : sellDelta < 0 ? `${points(sellDelta)} · stock grows faster than sales` : `${points(sellDelta)} vs ${periodInfo.previous}`}
          />
        ) : (
          <Kpi label="Value on sale" value={euro(stock?.value_on_sale ?? 0, 0)} sub="at your listing prices" />
        )}
      </section>

      <div className="flex flex-wrap gap-3">
        <RevenueChart weeks={data.revenue_weeks} />
        <StockBySet sets={data.stock_by_set ?? []} />

        <section aria-labelledby="overview-attention" className={cn(CARD, "flex min-w-0 flex-col flex-[1_1_420px] px-4 py-3.5")}>
          <h2 id="overview-attention" className={cn(H2, "mt-0 mb-1.5")}>Needs attention</h2>
          {alerts.length ? (
            <ul className="m-0 list-none p-0">{alerts}</ul>
          ) : (
            <p className={EMPTY}>Nothing needs attention.</p>
          )}
        </section>
      </div>
    </>
  );
}
