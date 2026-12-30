import { Badge } from "@/components/ui/badge";
import { useQuery } from "@tanstack/react-query";
import type { ColumnDef } from "@tanstack/react-table";
import { getRouteApi } from "@tanstack/react-router";
import { PlainLink } from "@/router/PlainLink";
import { MARKET_CODES } from "@/router/schemas";
import { toParams } from "@/router/search";
import { hasColumnFilters } from "@/table/useTableSearch";
import { useAction } from "../actions";
import type { MarketStatus } from "../api/account";
import { getSync, resolveConflict, type Conflict } from "../api/sync";
import MarketBadge, { marketName } from "../components/MarketBadge";
import DataTable, { type FilterSpec } from "../components/DataTable";
import { PageHead } from "../components/Header";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { DIM, FACTS, H2, HINT, SECTION, SECTION_HEAD, SUB } from "@/lib/styles";
import { cn } from "@/lib/utils";
import PageState from "../components/PageState";
import SyncPanel from "../components/SyncPanel";
import { capfirst, naturalday, time } from "../format";
import { useDocumentTitle } from "../hooks/useDocumentTitle";
import { useMe } from "../hooks/useMe";
import { MARKETS } from "./MarketFilter";
import { useShownGame } from "../game";

/** "Today, 18:05" like `{{ d|naturalday|capfirst }}, {{ d|time:"H:i" }}`, or "Never". */
const when = (iso: string | null) => (iso ? `${capfirst(naturalday(iso))}, ${time(iso)}` : "Never");

/** The account section of each market (its anchor on the Account page). */
const MARKET_ANCHOR: Record<MarketStatus["code"], string> = { cm: "cardmarket", ct: "cardtrader" };

const route = getRouteApi("/_app/$game/sync");

const SERVICE_FILTER: FilterSpec = {
  kind: "enum", param: "service", label: "Service", options: MARKET_CODES.map((value) => ({ value, label: marketName(value) })),
};

/** ledger/sync.html: the markets (synced from here, by the app), the conflicts the sync found and the log. */
export default function SyncPage() {
  const game = useShownGame();
  useDocumentTitle("Sync");
  const search = route.useSearch();
  const params = toParams(search);
  const query = useQuery({ queryKey: ["sync", params.toString()], queryFn: () => getSync(params), placeholderData: (prev) => prev });
  const me = useMe();
  const resolve = useAction(({ id, keep }: { id: number; keep: "ledger" | "remote" }) => resolveConflict(id, keep));
  if (!query.data) return <PageState error={query.error} />;
  const { pending_changes: pending, unpriced = 0, conflicts, log } = query.data;
  const markets = MARKETS.map((code): MarketStatus => me.data?.markets.find((m) => m.code === code)
    ?? { code, name: marketName(code), connected: false, status: "off", last_sync: null, handle: "" });

  const filtered = hasColumnFilters(search);
  const extraChips = search.q ? [{ label: `Search: ${search.q}`, clear: { q: undefined } }] : undefined;
  const NO_CONFLICTS = "No conflicts — Ledger and connected services agree.";

  /** "Keep Ledger" and "Keep remote": which side wins. */
  const choose = (d: Conflict) => (
    <>
      <Button type="button" variant="raised" size="sm" disabled={resolve.isPending}
        onClick={() => resolve.mutate({ id: d.id, keep: "ledger" })}>Keep Ledger</Button>
      <Button type="button" variant="ghost" size="sm" disabled={resolve.isPending}
        onClick={() => resolve.mutate({ id: d.id, keep: "remote" })}>Keep remote</Button>
    </>
  );

  const columns: ColumnDef<Conflict>[] = [
    {
      id: "card",
      header: "Card",
      meta: { sort: "name", filters: [{ kind: "text", param: "name", label: "Card" }] },
      cell: ({ row: { original: d } }) => (
        <>
          <div className="font-medium">{d.name}</div>
          <div className={SUB}>{d.set_code} · {d.condition} · {d.language}</div>
        </>
      ),
    },
    {
      id: "service", header: "Service", accessorKey: "service",
      meta: { sort: "service", filters: [SERVICE_FILTER], className: DIM },
    },
    {
      id: "ledger", header: "In Ledger", accessorKey: "local_value",
      meta: { filters: [{ kind: "text", param: "ledger", label: "In Ledger" }], className: "font-mono" },
    },
    {
      id: "remote", header: "On service", accessorKey: "remote_value",
      meta: { filters: [{ kind: "text", param: "remote", label: "On service" }], className: "font-mono text-warn" },
    },
    {
      id: "action",
      header: "Action",
      meta: { align: "right" },
      cell: ({ row: { original: d } }) => (
        <div className="flex justify-end gap-2">{choose(d)}</div>
      ),
    },
  ];

  return (
    <>
      <PageHead
        eyebrow="Connected markets"
        title="Sync"
      />

      <p className={cn(HINT, "m-0")}>
        Each market is synced from here, in a market window of the app with your session, when you press its Sync button. Nothing syncs by itself.
        {pending > 0 && ` ${pending} listing change${pending === 1 ? "" : "s"} wait${pending === 1 ? "s" : ""} for the next sync.`}
      </p>
      {unpriced > 0 && (
        <p className={cn(HINT, "m-0")} data-slot="unpriced">
          {unpriced} listing{unpriced === 1 ? "" : "s"} to publish {unpriced === 1 ? "has" : "have"} no price yet: left out of the sync until the market price is read or you set one.
          {" "}
          <PlainLink to="/$game/sale" params={{ game }} className="underline">See why in Listings</PlainLink>
        </p>
      )}

      <section className="grid grid-cols-[repeat(auto-fit,minmax(320px,1fr))] gap-5" aria-label="Markets">
        {markets.map((m) => {
          // The API counts them unfiltered (the table below may be filtered).
          const open = query.data.connections.find((c) => c.code === m.code)?.open_conflicts ?? 0;
          return (
            <Card asChild key={m.code} className="gap-[18px]">
              <article aria-label={m.name} data-market={m.code}>
              <div className="flex items-start justify-between gap-3">
                <div className="flex items-center gap-3">
                  <MarketBadge market={m.code} className="size-9 rounded-lg text-sm" />
                  <div>
                    <h2 className={cn(H2, "text-2xl")}>{m.name}</h2>
                    {m.handle && <div className={cn(HINT, "mt-1 font-mono")}>{m.handle}</div>}
                  </div>
                </div>
                <MarketState market={m} conflicts={open} />
              </div>
              <dl className={FACTS}>
                <div><dt>Last sync</dt><dd className="font-mono">{when(m.last_sync)}</dd></div>
              </dl>
              <SyncPanel market={m.code} />
              <div className="flex flex-wrap items-center gap-2.5">
                <Button asChild variant="ghost"><PlainLink to="/$game/settings" params={{ game }} hash={MARKET_ANCHOR[m.code]}>Settings</PlainLink></Button>
              </div>
              </article>
            </Card>
          );
        })}
      </section>

      <section className={SECTION} aria-labelledby="diff-title">
        <div className={SECTION_HEAD}>
          <h2 id="diff-title" className={H2}>Conflicts to resolve</h2>
          <span className={HINT}>Choose which source wins for each card</span>
        </div>
        <DataTable className="min-w-[820px]" columns={columns} data={conflicts} getRowId={(d) => String(d.id)}
          empty={filtered ? "No conflicts match the filters." : NO_CONFLICTS} extraChips={extraChips} />
      </section>

      <section className={SECTION} aria-labelledby="log-title">
        <h2 id="log-title" className={H2}>Activity log</h2>
        {log.length ? (
          <ol className="m-0 flex list-none flex-col rounded-[12px] border border-line bg-card p-0">
            {log.map((l, i) => (
              <li key={i} className="flex flex-wrap items-center gap-4 border-b border-line px-5 py-3.5 last:border-b-0">
                <time className="min-w-[130px] font-mono text-[13px] text-muted-foreground" dateTime={l.created_at}>
                  {capfirst(naturalday(l.created_at, "M j"))} {time(l.created_at, true)}
                </time>
                <span data-slot="log-dot" data-tone={l.level === "error" ? "error" : l.level === "warn" ? "warn" : "ok"}
                  className={cn("size-2 rounded-full", l.level === "error" ? "bg-danger" : l.level === "warn" ? "bg-warn" : "bg-ok")}>
                  <span className="sr-only">{l.level_label}</span>
                </span>
                <span className="min-w-[200px] flex-1 text-sm">{l.message}</span>
              </li>
            ))}
          </ol>
        ) : (
          <p className={cn(HINT, "m-0")}>No activity yet.</p>
        )}
      </section>
    </>
  );
}

/** The state of a market: its open conflicts, else its sync state. */
function MarketState({ market, conflicts }: { market: MarketStatus; conflicts: number }) {
  const dot = <span className="size-2 rounded-full bg-current" aria-hidden="true" />;
  if (market.status === "error") return <Badge variant="danger">{dot}Sync error</Badge>;
  if (conflicts) return <Badge variant="pending">{dot}{conflicts} conflict{conflicts === 1 ? "" : "s"}</Badge>;
  if (market.status === "ok") return <Badge variant="ok">{dot}In sync</Badge>;
  return <Badge variant="neutral">{dot}{market.status === "never" ? "Never synced" : "Not connected"}</Badge>;
}
