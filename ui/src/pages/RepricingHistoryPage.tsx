import { useQuery } from "@tanstack/react-query";
import { getRouteApi } from "@tanstack/react-router";
import type { ColumnDef } from "@tanstack/react-table";
import { useMemo } from "react";
import { PlainLink } from "@/router/PlainLink";
import { CONDITIONS, LANGUAGES, REPRICING_TRIGGERS } from "@/router/schemas";
import { toParams } from "@/router/search";
import { parseList } from "@/table/params";
import { hasColumnFilters, useTableSearch } from "@/table/useTableSearch";
import { getRun, getRuns, type PriceChange, type Run } from "../api/repricing";
import DataTable, { TableFoot, type FilterSpec } from "../components/DataTable";
import { PageHead } from "../components/Header";
import MarketBadge, { marketName } from "../components/MarketBadge";
import PageState from "../components/PageState";
import Pager from "../components/Pager";
import StatusPill from "../components/StatusPill";
import { NUM } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { dateTime, euro, intcomma } from "../format";
import { useDocumentTitle } from "../hooks/useDocumentTitle";
import { useGame } from "../game";
import { MARKETS } from "./MarketFilter";

const TRIGGER: Record<Run["trigger"], string> = { manual: "Run now", sync: "Before sync", adhoc: "Bulk reprice" };

/** "+€1,212.00", "−€35.50", "€0.00". */
export function signedEuro(value: string): string {
  const n = Number(value);
  if (!n) return euro("0", 2);
  return `${n > 0 ? "+" : "−"}${euro(value.replace(/^[-+]/, ""), 2)}`;
}

export const deltaTone = (value: string) => (Number(value) > 0 ? "ok" : Number(value) < 0 ? "bad" : undefined);

const TONE_TEXT = "data-[tone=ok]:text-ok data-[tone=bad]:text-danger";

/** A link back to the rules, over a page's title. */
export function BackToRules({ history = false }: { history?: boolean }) {
  const game = useGame();
  const cls = "font-sans text-xs font-semibold tracking-[.06em] text-brand uppercase no-underline";
  return history
    ? <PlainLink to="/$game/repricing/history" params={{ game }} className={cls}>← Repricing history</PlainLink>
    : <PlainLink to="/$game/repricing" params={{ game }} className={cls}>← Repricing rules</PlainLink>;
}

const historyRoute = getRouteApi("/_app/$game/repricing/history/");

/** Every run of the rules (the last 50): when, what started it and what it changed. */
export default function RepricingHistoryPage() {
  const game = useGame();
  useDocumentTitle("Repricing history");
  const search = historyRoute.useSearch();
  const params = toParams(search);
  const runs = useQuery({
    queryKey: ["repricing", "runs", params.toString()], queryFn: () => getRuns(params), placeholderData: (prev) => prev,
  });
  const columns = useMemo(() => runColumns(game), [game]);
  if (!runs.data) return <PageState error={runs.error} />;
  const filtered = hasColumnFilters(search);

  return (
    <>
      <PageHead eyebrow={<BackToRules />} title="Repricing history"
        meta={<span className="font-sans text-[13px]">The last 50 runs of your rules and what each one changed.</span>} />
      <section aria-label="Runs" className="overflow-auto rounded-lg border border-line bg-card">
        <DataTable className="min-w-[720px]" framed={false} columns={columns} data={runs.data.results}
          getRowId={(r) => String(r.id)}
          empty={filtered ? "No runs match the filters." : "No runs yet: press Run now on the rules page."} />
      </section>
    </>
  );
}

const cell = "py-2.5 text-[13px]";
const range = (param: string, label: string): FilterSpec => ({ kind: "range", param, label });

const runColumns = (game: string): ColumnDef<Run>[] => [
  {
    id: "started", header: "When",
    meta: { sort: "started", filters: [{ kind: "dates", param: "started", label: "When" }], className: cn(cell, "whitespace-nowrap") },
    cell: ({ row: { original: r } }) => (
      <>
        <PlainLink to="/$game/repricing/history/$id" params={{ game, id: r.id }} className="font-medium text-foreground no-underline hover:text-brand">
          {dateTime(r.started_at)}
        </PlainLink>
        {r.dry_run && <span className="ml-2 text-xs text-muted-foreground">dry run</span>}
      </>
    ),
  },
  {
    id: "trigger", header: "Trigger",
    meta: {
      filters: [{ kind: "enum", param: "trigger", label: "Trigger", options: REPRICING_TRIGGERS.map((value) => ({ value, label: TRIGGER[value] })) }],
      className: cell,
    },
    cell: ({ row: { original: r } }) => TRIGGER[r.trigger],
  },
  {
    id: "changes", header: "Changes", meta: { sort: "changes", filters: [range("changes", "Changes")], align: "right", className: cn(cell, NUM) },
    cell: ({ row: { original: r } }) => intcomma(r.changes),
  },
  {
    id: "raised", header: "Raised", meta: { sort: "raised", filters: [range("raised", "Raised")], align: "right", className: cn(cell, NUM, "text-ok") },
    cell: ({ row: { original: r } }) => intcomma(r.raised),
  },
  {
    id: "lowered", header: "Lowered", meta: { sort: "lowered", filters: [range("lowered", "Lowered")], align: "right", className: cn(cell, NUM, "text-danger") },
    cell: ({ row: { original: r } }) => intcomma(r.lowered),
  },
  {
    id: "delta", header: "Value delta", meta: { sort: "delta", filters: [range("delta", "Value delta")], align: "right", className: cn(cell, NUM) },
    cell: ({ row: { original: r } }) => <span data-tone={deltaTone(r.value_delta)} className={TONE_TEXT}>{signedEuro(r.value_delta)}</span>,
  },
  {
    id: "blocked", header: "Blocked", meta: { sort: "blocked", filters: [range("blocked", "Blocked")], align: "right", className: cn(cell, NUM) },
    cell: ({ row: { original: r } }) => intcomma(r.blocked),
  },
];

const runRoute = getRouteApi("/_app/$game/repricing/history/$id");

/** One run: its figures and every price it changed, paged. */
export function RepricingRunPage() {
  const { id } = runRoute.useParams();
  const search = runRoute.useSearch();
  const params = toParams(search);
  const run = useQuery({
    queryKey: ["repricing", "runs", id, params.toString()], queryFn: () => getRun(id, params), placeholderData: (prev) => prev,
  });
  useDocumentTitle(run.data ? `Repricing run ${dateTime(run.data.started_at)}` : "Repricing run");
  if (!run.data) return <PageState error={run.error} />;
  const r = run.data;

  return (
    <>
      <PageHead eyebrow={<BackToRules history />}
        title={`Run of ${dateTime(r.started_at)}`}
        meta={<span className="font-sans text-[13px]">{TRIGGER[r.trigger]}{r.dry_run && " · dry run"}</span>} />
      <dl aria-label="Run figures" className="m-0 grid gap-px overflow-hidden rounded-lg border border-line bg-line grid-cols-5">
        <Figure label="Changes" value={intcomma(r.changes)} />
        <Figure label="Raised" value={intcomma(r.raised)} tone="ok" />
        <Figure label="Lowered" value={intcomma(r.lowered)} tone="bad" />
        <Figure label="Value delta" value={signedEuro(r.value_delta)} tone={deltaTone(r.value_delta)} />
        <Figure label="Blocked by floors" value={intcomma(r.blocked)} />
      </dl>
      <div className="flex flex-col gap-3">
        <ChangesTable label="Changes" changes={r.results} />
        <TableFoot>
          <span>Showing {intcomma(r.results.length)} of {intcomma(r.count)}</span>
          <Pager page={r.page} numPages={r.num_pages} />
        </TableFoot>
      </div>
    </>
  );
}

function Figure({ label, value, tone }: { label: string; value: string; tone?: "ok" | "bad" }) {
  return (
    <div className="flex flex-col gap-1 bg-card px-4 py-3.5">
      <dt className="text-[11px] font-semibold tracking-[.05em] text-muted-foreground uppercase">{label}</dt>
      <dd data-tone={tone} className={cn("m-0 font-mono text-xl font-medium tabular-nums", TONE_TEXT)}>{value}</dd>
    </div>
  );
}

/** The market, set and rule filters' fixed options and the Card column's. */
const choices = (values: readonly string[]) => values.map((value) => ({ value, label: value }));
const MARKET_FILTER: FilterSpec = {
  kind: "enum", param: "market", label: "Market", options: MARKETS.map((value) => ({ value, label: marketName(value) })),
};
const cardFilters = (sets: string[]): FilterSpec[] => [
  { kind: "text", param: "q", label: "Card" },
  { kind: "enum", param: "set", label: "Set", options: choices(sets) },
  { kind: "enum", param: "cond", label: "Condition", options: choices(CONDITIONS) },
  { kind: "enum", param: "lang", label: "Language", options: choices(LANGUAGES) },
  { kind: "enum", param: "foil", label: "Foil", options: [{ value: "1", label: "Foil" }, { value: "0", label: "Non-foil" }] },
];
const ruleFilters: FilterSpec[] = [
  { kind: "text", param: "rule", label: "Rule" },
  { kind: "enum", param: "blocked", label: "Held by floor", options: [{ value: "1", label: "Blocked only" }] },
];

const changeColumns = (sets: string[]): ColumnDef<PriceChange>[] => [
  {
    id: "card", header: "Card", meta: { sort: "name", filters: cardFilters(sets), className: cell },
    cell: ({ row: { original: c } }) => (
      <>
        <span className="font-medium">{c.name}</span>
        <span className="mt-0.5 block font-mono text-xs text-muted-foreground">
          {[c.set_code, c.condition, c.language].filter(Boolean).join(" · ")}
          {c.foil && <span className="ml-1.5 text-foil">foil</span>}
        </span>
      </>
    ),
  },
  {
    id: "market", header: "Market", meta: { sort: "market", filters: [MARKET_FILTER], className: cell },
    cell: ({ row: { original: c } }) => <MarketBadge market={c.market} />,
  },
  {
    id: "from", header: "From", meta: { sort: "old", filters: [range("old", "From")], align: "right", className: cn(cell, NUM, "text-muted-foreground line-through") },
    cell: ({ row: { original: c } }) => euro(c.from, 2),
  },
  {
    id: "to", header: "To", meta: { sort: "new", filters: [range("new", "To")], align: "right", className: cn(cell, NUM, "font-medium") },
    cell: ({ row: { original: c } }) => (
      <span data-tone={Number(c.to) > Number(c.from) ? "ok" : "bad"} className={TONE_TEXT}>{euro(c.to, 2)}</span>
    ),
  },
  {
    id: "rule", header: "Rule", meta: { sort: "rule", filters: ruleFilters, className: cn(cell, "text-[12.5px]") },
    cell: ({ row: { original: c } }) => (
      <span className="flex flex-wrap items-center gap-1.5">
        {c.rule ?? <span className="text-muted-foreground">No price rule</span>}
        {c.floor_rule && <span className="text-muted-foreground">· floor: {c.floor_rule}</span>}
        {c.blocked_by_floor && <StatusPill tone="warn">Held by floor</StatusPill>}
      </span>
    ),
  },
];

/**
 * The price changes of a run or of the preview: card, market, from → to, the rule that set it and the floor, with
 * the column sort and filters of the URL (the sets offered are the ones on screen and the selected).
 */
export function ChangesTable({ label, changes }: { label: string; changes: PriceChange[] }) {
  const { search } = useTableSearch();
  const selectedSets = String(search.set ?? "");
  const sets = useMemo(
    () => [...new Set([...changes.map((c) => c.set_code), ...parseList(selectedSets)])].sort(),
    [changes, selectedSets],
  );
  const columns = useMemo(() => changeColumns(sets), [sets]);
  const filtered = hasColumnFilters(search);
  return (
    <section aria-label={label} className="overflow-auto rounded-lg border border-line bg-card">
      <DataTable className="min-w-[760px]" framed={false} columns={columns} data={changes}
        getRowId={(c) => `${c.listing_id}-${c.market}`} empty={filtered ? "No price changes match the filters." : "No price changes."} />
    </section>
  );
}
