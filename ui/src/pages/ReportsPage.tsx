import { keepPreviousData, useQuery } from "@tanstack/react-query";
import type { ColumnDef } from "@tanstack/react-table";
import { useState, type ReactNode } from "react";
import { useNavigate, useSearch } from "@tanstack/react-router";
import { PlainLink } from "@/router/PlainLink";
import { DEFAULT_RANGE, isYmd, REPORT_RANGES, reportsSearch, type ReportsSearch } from "@/router/schemas";
import { toParams, withFilter } from "@/router/search";
import { useGames } from "../api/games";
import { getReport, setsCsvUrl, type Report, type ReportParams } from "../api/reports";
import DataTable from "../components/DataTable";
import MarketBadge, { marketName } from "../components/MarketBadge";
import PageState from "../components/PageState";
import { TIME_ZONE, euro, intcomma, pluralize } from "../format";
import { useGame } from "../game";
import { useDocumentTitle } from "../hooks/useDocumentTitle";
import MarketFilter from "./MarketFilter";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { EMPTY, NUM } from "@/lib/styles";
import { cn } from "@/lib/utils";

// Reports.dc.html, at `/<game>/reports`: the game is the one chosen in the
// layout (never all of them); the period and market live in the URL: `?range=quarter|ytd|12m|custom` (none = last 30
// days), `from`/`to` for custom, `market=cm|ct`.

const CARD = "rounded-lg border border-line bg-card";
const H2 = "m-0 text-sm font-semibold";
const MINUS = "−";

type RangeKey = (typeof REPORT_RANGES)[number];

const RANGES: { key: RangeKey; label: string }[] = [
  { key: "30d", label: "Last 30 days" },
  { key: "quarter", label: "This quarter" },
  { key: "ytd", label: "Year to date" },
  { key: "12m", label: "12 months" },
  { key: "custom", label: "Custom…" },
];

const MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/** Today in Europe/Rome as "YYYY-MM-DD". */
const todayYmd = () => new Intl.DateTimeFormat("en-CA", { timeZone: TIME_ZONE, year: "numeric", month: "2-digit", day: "2-digit" }).format(new Date());

const toDate = (ymd: string) => new Date(`${ymd}T00:00:00Z`);
const fromDate = (d: Date) => d.toISOString().slice(0, 10);

function addDays(ymd: string, days: number): string {
  const d = toDate(ymd);
  d.setUTCDate(d.getUTCDate() + days);
  return fromDate(d);
}

/** The first and last day of a preset range, ending today. */
export function rangeDates(range: Exclude<RangeKey, "custom">, today: string): { from: string; to: string } {
  const [y, m] = today.split("-").map(Number);
  switch (range) {
    case "quarter":
      return { from: `${y}-${String(Math.floor((m - 1) / 3) * 3 + 1).padStart(2, "0")}-01`, to: today };
    case "ytd":
      return { from: `${y}-01-01`, to: today };
    case "12m":
      return { from: addDays(`${y - 1}${today.slice(4)}`.replace(/-02-29$/, "-02-28"), 1), to: today };
    default:
      return { from: addDays(today, -29), to: today };
  }
}

/** "2 Nov 2026", or "2 Nov" without the year. */
function dayLabel(ymd: string, year = true): string {
  const [y, m, d] = ymd.slice(0, 10).split("-").map(Number);
  return `${d} ${MONTHS[m - 1]}${year ? ` ${y}` : ""}`;
}

/** "1 Sep – 22 Nov 2026", the year only once when both days share it. */
function rangeLabel(from: string, to: string): string {
  return `${dayLabel(from, from.slice(0, 4) !== to.slice(0, 4))} – ${dayLabel(to)}`;
}

/** ISO 8601 week number of a "YYYY-MM-DD" date. */
function isoWeek(ymd: string): number {
  const d = toDate(ymd.slice(0, 10));
  d.setUTCDate(d.getUTCDate() + 3 - ((d.getUTCDay() + 6) % 7)); // the Thursday of the week
  const jan4 = new Date(Date.UTC(d.getUTCFullYear(), 0, 4));
  return 1 + Math.round(((d.getTime() - jan4.getTime()) / 86400000 - 3 + ((jan4.getUTCDay() + 6) % 7)) / 7);
}

const pct = (value: string | null) => (value === null ? "—" : `${Number(value).toFixed(1)}%`);

/** A euro amount with a true minus sign (−€120). */
function signedEuro(value: string | null, digits: 0 | 2 = 0): string {
  if (value === null) return "—";
  return Number(value) < 0 ? `${MINUS}${euro(value.replace(/^-/, ""), digits)}` : euro(value, digits);
}

/** The change of the net sales against the previous period, null when there is nothing to compare with. */
function salesDelta(kpis: Report["kpis"]): number | null {
  const prev = Number(kpis.net_sales_prev);
  if (!prev) return null;
  return ((Number(kpis.net_sales) - prev) / prev) * 100;
}

const arrow = (delta: number) => (delta < 0 ? `▼ ${MINUS}${Math.abs(delta).toFixed(1)}%` : `▲ +${delta.toFixed(1)}%`);

const countryNames = (() => {
  try {
    return new Intl.DisplayNames(["en"], { type: "region" });
  } catch {
    return null;
  }
})();

function countryName(code: string): string {
  if (!code) return "Unknown";
  try {
    return countryNames?.of(code.toUpperCase()) ?? code;
  } catch {
    return code;
  }
}

/** The "Profit by set" table's params of the URL (its ordering and column filters), beside the page's period and market. */
function setTableParams(search: ReportsSearch): URLSearchParams {
  const { range: _range, from: _from, to: _to, market: _market, ...table } = search;
  return toParams(table);
}

/** The range and market of the URL and the game of the path, resolved to what the API needs. */
function useReportParams() {
  const search = reportsSearch.parse(useSearch({ strict: false }));
  const { range, from, to, market = "" } = search;
  const { data: games } = useGames();
  const today = todayYmd();
  let dates = rangeDates(range === "custom" ? "30d" : range, today);
  if (range === "custom") {
    if (from && to) dates = from <= to ? { from, to } : { from: to, to: from };
  }
  const game = useGame();
  const gameName = games?.find((g) => g.slug === game)?.name ?? game;
  return { range, game, gameName, market, api: { ...dates, game, market } satisfies ReportParams, table: setTableParams(search) };
}

// ---------------------------------------------------------------------------------------------------- the chart

/** Round axis steps: 1, 2, 2.5, 5 × 10ⁿ. */
function niceStep(max: number, ticks: number): number {
  const raw = max / ticks;
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 2.5, 5, 10].find((s) => s * mag >= raw) ?? 10;
  return step * mag;
}

/** Axis labels: in full under 10,000, compact above (one style per axis). */
const tickLabel = (value: number, compact: boolean) => (compact ? `€${value / 1000}K` : `€${intcomma(value)}`);

type Week = Report["weeks"][number];

/**
 * Weekly columns from one baseline: net sales (light) beside gross profit (full colour). Hover shows a week's
 * figures; the same numbers are in the table under the chart. A negative profit draws no column.
 */
function WeeklyChart({ weeks, withProfit }: { weeks: Week[]; withProfit: boolean }) {
  const [hover, setHover] = useState<number | null>(null);
  const sales = weeks.map((w) => Number(w.net_sales));
  const profits = weeks.map((w) => Math.max(0, Number(w.profit ?? 0)));
  const peak = Math.max(0, ...sales, ...(withProfit ? profits : []));
  const step = peak > 0 ? niceStep(peak, 4) : 1;
  const top = peak > 0 ? Math.ceil(peak / step) * step : 1;
  const ticks = Array.from({ length: Math.round(top / step) + 1 }, (_, i) => i * step);
  const labels = weeks.map((w) => `W${isoWeek(w.week_start)}`);
  const every = Math.max(1, Math.ceil(weeks.length / 12));
  const shown = (i: number) => i % every === 0;
  const height = (v: number) => `${(v / top) * 100}%`;
  const compactTicks = top >= 10000;
  const hovered = hover === null ? null : weeks[hover];

  return (
    <div className="flex flex-col gap-1.5">
      <div className="flex gap-2">
        <div aria-hidden="true" className="relative h-[200px] w-12 flex-none font-mono text-[10.5px] text-muted-foreground tabular-nums">
          {ticks.map((t) => (
            <span key={t} className="absolute right-0 translate-y-1/2" style={{ bottom: height(t) }}>{tickLabel(t, compactTicks)}</span>
          ))}
        </div>
        <div className="relative h-[200px] min-w-0 flex-1" onMouseLeave={() => setHover(null)}>
          {ticks.map((t) => (
            <div key={t} aria-hidden="true" className="absolute inset-x-0 border-t border-line" style={{ bottom: height(t) }} />
          ))}
          <div aria-hidden="true" className={cn("absolute inset-0 flex items-end", weeks.length > 20 ? "gap-px" : "gap-2.5")}>
            {weeks.map((w, i) => (
              <div
                key={w.week_start}
                data-week={w.week_start}
                onMouseEnter={() => setHover(i)}
                className={cn("flex h-full min-w-0 flex-[1_1_0] items-end justify-center gap-[2px]", hover === i && "bg-muted/60")}
              >
                <div
                  data-series="net_sales"
                  className={cn("max-w-[24px] flex-[1_1_0] rounded-t-[3px]", withProfit ? "bg-chart-2" : "bg-primary")}
                  style={{ height: height(sales[i]) }}
                />
                {withProfit && (
                  <div data-series="profit" className="max-w-[24px] flex-[1_1_0] rounded-t-[3px] bg-primary" style={{ height: height(profits[i]) }} />
                )}
              </div>
            ))}
          </div>
          {hovered && hover !== null && (
            <div
              role="tooltip"
              className="pointer-events-none absolute top-1 z-10 flex -translate-x-1/2 flex-col gap-0.5 rounded-md border border-line bg-card px-2.5 py-2 text-xs whitespace-nowrap shadow-md"
              style={{ left: `${Math.min(85, Math.max(15, ((hover + 0.5) / weeks.length) * 100))}%` }}
            >
              <span className="font-semibold">{labels[hover]} · week of {dayLabel(hovered.week_start)}</span>
              <span className="flex items-center gap-1.5 text-muted-foreground">
                <span aria-hidden="true" className={cn("size-2.5 rounded-[2px]", withProfit ? "bg-chart-2" : "bg-primary")} />
                Net sales <span className="ml-auto pl-3 font-mono text-foreground tabular-nums">{euro(hovered.net_sales, 2)}</span>
              </span>
              {withProfit && (
                <span className="flex items-center gap-1.5 text-muted-foreground">
                  <span aria-hidden="true" className="size-2.5 rounded-[2px] bg-primary" />
                  Gross profit <span className="ml-auto pl-3 font-mono text-foreground tabular-nums">{signedEuro(hovered.profit, 2)}</span>
                </span>
              )}
            </div>
          )}
        </div>
      </div>
      <div aria-hidden="true" className={cn("ml-14 flex font-mono text-[10.5px] text-muted-foreground", weeks.length > 20 ? "gap-px" : "gap-2.5")}>
        {labels.map((label, i) => (
          <span key={weeks[i].week_start} className="min-w-0 flex-[1_1_0] overflow-visible text-center whitespace-nowrap">
            {shown(i) ? label : ""}
          </span>
        ))}
      </div>
      <details className="text-xs text-muted-foreground print:hidden">
        <summary className="cursor-pointer select-none">View as table</summary>
        <table className="mt-2 w-full border-collapse text-[12.5px] text-foreground">
          <thead>
            <tr className="text-left text-muted-foreground">
              <th scope="col" className="py-1 font-medium">Week</th>
              <th scope="col" className="py-1 text-right font-medium">Net sales</th>
              {withProfit && <th scope="col" className="py-1 text-right font-medium">Gross profit</th>}
            </tr>
          </thead>
          <tbody>
            {weeks.map((w, i) => (
              <tr key={w.week_start} className="border-t border-line">
                <td className="py-1">{labels[i]} · {dayLabel(w.week_start)}</td>
                <td className={cn(NUM, "py-1")}>{euro(w.net_sales, 2)}</td>
                {withProfit && <td className={cn(NUM, "py-1")}>{signedEuro(w.profit, 2)}</td>}
              </tr>
            ))}
          </tbody>
        </table>
      </details>
    </div>
  );
}

function chartSummary(weeks: Week[], withProfit: boolean): string {
  if (!weeks.length) return "No weeks in this period";
  const sales = weeks.map((w) => Number(w.net_sales));
  let text = `${weeks.length} week${pluralize(weeks.length)}, net sales between ${euro(Math.min(...sales), 0)} and ${euro(Math.max(...sales), 0)}`;
  const profits = weeks.filter((w) => w.profit !== null).map((w) => Number(w.profit));
  if (withProfit && profits.length) text += `, gross profit between ${signedEuro(String(Math.min(...profits)))} and ${signedEuro(String(Math.max(...profits)))}`;
  return text;
}

// ---------------------------------------------------------------------------------------------------- pieces

type Tone = "ok" | "danger";

function Kpi({ label, value, sub, tone }: { label: string; value: string; sub: ReactNode; tone?: Tone }) {
  return (
    <div className="flex min-w-0 flex-col gap-1 border-line px-4 py-3.5 not-last:border-r">
      <span className="text-[11px] font-semibold tracking-[.05em] text-muted-foreground uppercase">{label}</span>
      <span className="font-mono text-xl font-medium">{value}</span>
      <span
        data-tone={tone}
        className={cn("text-xs", tone === "ok" ? "text-ok" : tone === "danger" ? "text-danger" : "text-muted-foreground")}
      >
        {sub}
      </span>
    </div>
  );
}

function Kpis({ kpis }: { kpis: Report["kpis"] }) {
  const delta = salesDelta(kpis);
  const money = (v: string) => euro(v, 0);
  const net = Number(kpis.net_sales);
  const profit = kpis.gross_profit;
  const coverage = kpis.profit_coverage_pct === null ? null : Number(kpis.profit_coverage_pct);
  const fees = Number(kpis.fees);
  const postage = Number(kpis.postage);
  let profitSub: ReactNode = "no sales";
  if (profit !== null) {
    const share = net ? `${((Number(profit) / net) * 100).toFixed(1)}% of net sales` : "";
    // An item without a cost (pulled from a booster or a box) counts €0.
    const note = coverage !== null && coverage < 100 ? `no cost on ${(100 - coverage).toFixed(0)}% of sales, counted €0` : "";
    profitSub = [share, note].filter(Boolean).join(" · ");
  }
  const goods = Number(kpis.cost_of_goods);
  const netProfitSub = [
    goods ? `after postage and ${euro(goods, 2)} of item costs` : "after postage",
    coverage !== null && coverage < 100 ? "no cost counted €0" : "",
  ].filter(Boolean).join(" · ");
  return (
    <section
      aria-label="Key figures"
      className={cn(CARD, "grid grid-cols-[repeat(auto-fit,minmax(170px,1fr))] overflow-hidden")}
    >
      <Kpi
        label="Net sales" value={money(kpis.net_sales)}
        tone={delta === null ? undefined : delta < 0 ? "danger" : "ok"}
        sub={delta === null ? "no sales in the previous period" : `${arrow(delta)} vs previous period`}
      />
      <Kpi label="Gross profit" value={profit === null ? "—" : signedEuro(profit)} sub={profitSub} />
      <Kpi
        label="Net profit" value={signedEuro(kpis.net_profit, 2)} tone={Number(kpis.net_profit) < 0 ? "danger" : undefined}
        sub={netProfitSub}
      />
      <Kpi
        label="Orders" value={intcomma(kpis.orders)}
        sub={kpis.avg_basket === null ? "—" : `avg. basket ${euro(kpis.avg_basket, 2)}`}
      />
      <Kpi
        label="Fees & postage" value={euro((fees + postage).toFixed(2), 2)} tone={fees + postage > 0 ? "danger" : undefined}
        sub={`market fees ${euro(fees, 2)} · postage ${euro(postage, 2)}`}
      />
    </section>
  );
}

/** The thin split of the net sales between the markets: one whole, a 2px gap between the parts. */
function MarketSplit({ markets }: { markets: Report["by_market"] }) {
  const parts = markets.filter((m) => Number(m.share_pct) > 0);
  const label = `Net sales split: ${markets.map((m) => `${marketName(m.market)} ${Math.round(Number(m.share_pct))}%`).join(", ")}`;
  return (
    <div role="img" aria-label={label} className="flex h-2.5 gap-[2px]">
      {parts.map((m) => (
        <div
          key={m.market}
          data-market={m.market}
          title={`${marketName(m.market)}: ${Math.round(Number(m.share_pct))}%`}
          className={cn("rounded-full", m.market === "cm" ? "bg-market-cm" : "bg-market-ct")}
          style={{ width: `${m.share_pct}%` }}
        />
      ))}
    </div>
  );
}

function ByMarket({ markets }: { markets: Report["by_market"] }) {
  return (
    <section aria-labelledby="reports-markets" className={cn(CARD, "flex min-w-0 flex-[1_1_320px] flex-col gap-3.5 p-4")}>
      <h2 id="reports-markets" className={H2}>By market</h2>
      {markets.length ? (
        <>
          <MarketSplit markets={markets} />
          {markets.map((m) => (
            <div key={m.market} className="flex flex-col gap-2 border-t border-line pt-2.5">
              <div className="flex items-center gap-2">
                <MarketBadge market={m.market} />
                <span className="flex-grow text-[13.5px] font-semibold">{marketName(m.market)}</span>
                <span className="font-mono text-[12.5px] text-muted-foreground">{Math.round(Number(m.share_pct))}% of sales</span>
              </div>
              <dl className="m-0 grid grid-cols-2 gap-x-3 gap-y-1.5 text-[12.5px]">
                {[
                  ["Net sales", euro(m.net_sales, 0)],
                  ["Orders", intcomma(m.orders)],
                  ["Fees", euro(m.fees, 2)],
                  ["Margin", pct(m.margin_pct)],
                ].map(([term, value]) => (
                  <div key={term} className="flex justify-between gap-2">
                    <dt className="text-muted-foreground">{term}</dt>
                    <dd className="m-0 font-mono">{value}</dd>
                  </div>
                ))}
              </dl>
            </div>
          ))}
        </>
      ) : (
        <p className={EMPTY}>No sales.</p>
      )}
    </section>
  );
}

type SetRow = Report["by_set"][number];

const SET_COLUMNS: ColumnDef<SetRow, any>[] = [
  {
    id: "set",
    header: "Set",
    meta: { sort: "set", filters: [{ kind: "text", param: "set", label: "Set" }] },
    cell: ({ row }) => (
      <>
        <span className="font-medium">{row.original.name}</span> <span className="text-[11.5px] text-muted-foreground">{row.original.code}</span>
      </>
    ),
  },
  { id: "units", header: "Units", meta: { sort: "units", filters: [{ kind: "range", param: "units", label: "Units" }], align: "right", className: NUM }, cell: ({ row }) => intcomma(row.original.units) },
  { id: "sales", header: "Net sales", meta: { sort: "sales", filters: [{ kind: "range", param: "sales", label: "Net sales" }], align: "right", className: NUM }, cell: ({ row }) => euro(row.original.net_sales, 0) },
  { id: "profit", header: "Profit", meta: { sort: "profit", filters: [{ kind: "range", param: "profit", label: "Profit" }], align: "right", className: NUM }, cell: ({ row }) => signedEuro(row.original.profit) },
  { id: "margin", header: "Margin", meta: { sort: "margin", filters: [{ kind: "range", param: "margin", label: "Margin" }], align: "right", className: NUM }, cell: ({ row }) => pct(row.original.margin_pct) },
  {
    id: "days",
    header: "Days to sell",
    meta: { sort: "days", filters: [{ kind: "range", param: "days", label: "Days to sell" }], align: "right", className: cn(NUM, "text-muted-foreground") },
    cell: ({ row }) => (row.original.days_to_sell === null ? "—" : intcomma(Math.round(row.original.days_to_sell))),
  },
];

function ByCountry({ countries }: { countries: Report["by_country"] }) {
  return (
    <section aria-labelledby="reports-countries" className={cn(CARD, "flex min-w-0 flex-[1_1_280px] flex-col gap-0.5 px-4 py-3.5")}>
      <h2 id="reports-countries" className={cn(H2, "mb-2")}>Orders by country</h2>
      {countries.length ? (
        <ul className="m-0 list-none p-0">
          {countries.map((c) => (
            <li key={c.code || "unknown"} className="flex flex-col gap-1.5 border-b border-line py-[7px] text-[13px] last:border-b-0">
              <div className="flex items-center gap-2.5">
                <span className="rounded-[4px] bg-muted px-1.5 py-0.5 font-mono text-[11.5px] font-semibold">{c.code || "··"}</span>
                <span className="flex-grow">{countryName(c.code)}</span>
                <span className="font-mono">{intcomma(c.orders)}</span>
                <span className="w-11 text-right font-mono text-muted-foreground">{Math.round(Number(c.share_pct))}%</span>
              </div>
              <div aria-hidden="true" className="h-1 rounded-full bg-muted">
                <div className="h-full rounded-full bg-primary" style={{ width: `${Math.min(100, Number(c.share_pct))}%` }} />
              </div>
            </li>
          ))}
        </ul>
      ) : (
        <p className={EMPTY}>No countries.</p>
      )}
    </section>
  );
}

function Empty() {
  return (
    <section className={cn(CARD, "flex flex-col items-center gap-1.5 px-5 py-12 text-center")}>
      <h2 className={H2}>No orders in this period</h2>
      <p className="m-0 text-[13px] text-muted-foreground">Pick a longer range, or another game or market.</p>
    </section>
  );
}

// ---------------------------------------------------------------------------------------------------- the page

/** Where the page's links start from: `to="."` is the Reports with another query. */
const FROM = "/$game/reports";

function RangeTabs({ range, api }: { range: RangeKey; api: { from: string; to: string } }) {
  const search = reportsSearch.parse(useSearch({ strict: false }));
  return (
    <nav aria-label="Period" className="flex flex-wrap items-center gap-1">
      {RANGES.map((r) => {
        const on = r.key === range;
        const changes: Partial<ReportsSearch> = r.key === "custom"
          ? { range: "custom", from: api.from, to: api.to }
          : { range: r.key === DEFAULT_RANGE ? undefined : r.key, from: undefined, to: undefined };
        return (
          <PlainLink
            key={r.key}
            from={FROM}
            to="."
            search={withFilter<Record<string, unknown>>(changes)(search)}
            current={on ? "true" : false}
            className={cn(
              "inline-flex items-center whitespace-nowrap text-[13px] text-text-3 no-underline hover:text-foreground",
              "rounded-md border border-line px-3 py-[7px]",
              on && "border-foreground bg-foreground font-semibold text-background hover:text-background",
            )}
          >
            {r.label}
          </PlainLink>
        );
      })}
    </nav>
  );
}

function CustomDates({ from, to }: { from: string; to: string }) {
  const navigate = useNavigate();
  const set = (key: "from" | "to", value: string) => {
    if (isYmd(value)) {
      void navigate({ to: ".", search: withFilter<Record<string, unknown>>({ [key]: value }), replace: true });
    }
  };
  return (
    <div className="flex items-center gap-1.5 print:hidden">
      <Input type="date" aria-label="From" value={from} max={to} onChange={(e) => set("from", e.target.value)} className="h-[34px] min-h-0 w-auto text-[13px]" />
      <span className="text-muted-foreground">–</span>
      <Input type="date" aria-label="To" value={to} min={from} onChange={(e) => set("to", e.target.value)} className="h-[34px] min-h-0 w-auto text-[13px]" />
    </div>
  );
}

function useReport() {
  const params = useReportParams();
  const { from, to, game, market } = params.api;
  const query = useQuery({
    queryKey: ["report", from, to, game, market, params.table.toString()],
    queryFn: () => getReport(params.api, params.table),
    placeholderData: keepPreviousData,
  });
  return { ...params, query };
}

function DesktopReports() {
  const { range, gameName, api, query } = useReport();
  const data = query.data;
  const context = `${rangeLabel(data?.range.from ?? api.from, data?.range.to ?? api.to)} · ${gameName} · net of market fees`;

  return (
    <>
      <header className="flex flex-wrap items-end justify-between gap-3">
        <div className="flex flex-col gap-1">
          <h1 className="m-0 text-[22px] font-semibold tracking-[-.01em]">Reports</h1>
          <span className="text-[13px] text-muted-foreground">Sales, profit and costs over time, ready to hand to your accountant.</span>
        </div>
        <div className="flex flex-wrap items-center gap-2 print:hidden">
          <MarketFilter />
          <Button variant="primary" className="min-h-[38px]" onClick={() => window.print()}>Export PDF</Button>
        </div>
      </header>

      <div className="flex flex-wrap items-center gap-2">
        <div className="print:hidden"><RangeTabs range={range} api={api} /></div>
        {range === "custom" && <CustomDates from={api.from} to={api.to} />}
        <span className="ml-auto text-[12.5px] text-muted-foreground">{context}</span>
      </div>

      {!data ? (
        <PageState error={query.error} />
      ) : data.kpis.orders === 0 ? (
        <Empty />
      ) : (
        <>
          <Kpis kpis={data.kpis} />
          <div className="flex flex-wrap gap-3">
            <section
              aria-labelledby="reports-weeks"
              className={cn(CARD, "flex min-w-0 flex-[2_1_560px] flex-col gap-3 px-4 pt-4 pb-3 break-inside-avoid")}
            >
              <div className="flex flex-wrap items-baseline justify-between gap-2">
                <h2 id="reports-weeks" className={H2}>Net sales and profit by week</h2>
                <div className="flex gap-3.5 text-xs text-text-3" aria-hidden="true">
                  <span className="flex items-center gap-1.5"><span className="size-2.5 rounded-[2px] bg-chart-2" />Net sales</span>
                  <span className="flex items-center gap-1.5"><span className="size-2.5 rounded-[2px] bg-primary" />Gross profit</span>
                </div>
              </div>
              <figure className="m-0" aria-label={chartSummary(data.weeks, true)}>
                <WeeklyChart weeks={data.weeks} withProfit />
              </figure>
            </section>
            <ByMarket markets={data.by_market} />
          </div>
          <div className="flex flex-wrap gap-3">
            <section aria-labelledby="reports-sets" className={cn(CARD, "min-w-0 flex-[3_1_560px] overflow-x-auto")}>
              <div className="flex items-center justify-between px-4 pt-3.5 pb-1.5">
                <h2 id="reports-sets" className={H2}>Profit by set</h2>
                <a href={setsCsvUrl(api)} download className="text-[12.5px] text-brand no-underline hover:underline print:hidden">Download CSV</a>
              </div>
              <DataTable
                columns={SET_COLUMNS} data={data.by_set} empty="No sets." framed={false} className="min-w-[560px]"
                getRowId={(s) => `${s.game}:${s.code}:${s.name}`}
              />
            </section>
            <ByCountry countries={data.by_country} />
          </div>
        </>
      )}
    </>
  );
}

/** Reports: net sales, profit, fees and where they come from, over a period of the user's choice. */
export default function ReportsPage() {
  useDocumentTitle("Reports");
  return <DesktopReports />;
}
