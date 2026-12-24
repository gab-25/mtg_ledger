import { useQuery } from "@tanstack/react-query";
import { PlainLink } from "@/router/PlainLink";
import { toParams } from "@/router/search";
import { getRouteApi } from "@tanstack/react-router";
import { useAction } from "../actions";
import { useGames, type Game } from "../api/games";
import { deleteRule, getPreview, getRules, reorderRules, runRepricing, updateRule, type RepricingPreview, type Rule } from "../api/repricing";
import { TableFoot } from "../components/DataTable";
import { PageHead } from "../components/Header";
import { PencilIcon, TrashIcon } from "../components/icons";
import MarketBadge, { marketName } from "../components/MarketBadge";
import PageState from "../components/PageState";
import Pager from "../components/Pager";
import StatusPill, { type Tone } from "../components/StatusPill";
import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";
import { euro, intcomma, pluralize } from "../format";
import { DIALOG_STATE, useDialogParam } from "../hooks/useDialogParam";
import { useDocumentTitle } from "../hooks/useDocumentTitle";
import { MARKETS } from "./MarketFilter";
import { BackToRules, ChangesTable, deltaTone, signedEuro } from "./RepricingHistoryPage";
import RuleDialog, { conditionText, KIND_LABEL, RULES_KEY, Switch, thenText } from "./RuleDialog";
import { useGame } from "../game";

const KIND_TONE: Record<Rule["kind"], Tone> = { price: "info", floor: "warn", over_time: "off" };

const SUBTITLE =
  "Automatic prices for your Cardmarket and CardTrader listings, worked out in CardLedger and checked against floors. Changed prices go out with the next sync.";

/** "2,140 listings · last run moved 61 prices · blocked 37 price drops last run". */
export function statsText(r: Rule): string {
  const { matched, last_moved, last_blocked } = r.stats;
  const parts = [`${intcomma(matched)} ${pluralize(matched, "listing", "listings")}`];
  if (last_moved !== null) parts.push(`last run moved ${intcomma(last_moved)} ${pluralize(last_moved, "price", "prices")}`);
  if (last_blocked) parts.push(`blocked ${intcomma(last_blocked)} price ${pluralize(last_blocked, "drop", "drops")} last run`);
  return parts.join(" · ");
}

const ICON_BUTTON = "size-9 min-h-9 border-0 bg-transparent text-text-2 hover:bg-surface-2";

/**
 * Repricing rules (Repricing.dc.html): the ordered rules (the first matching price rule sets a listing's price, floors
 * apply last) and, on the right, what a run would change now. Rules open in ModalNewRule (`?rule=new|<id>`).
 */
export default function RepricingPage() {
  const game = useGame();
  const dialog = useDialogParam("rule");
  useDocumentTitle("Repricing rules");
  const rules = useQuery({ queryKey: RULES_KEY, queryFn: getRules });
  const { data: games } = useGames();
  if (!rules.data) return <PageState error={rules.error} />;
  const list = rules.data.results;

  return (
    <>
      <PageHead
        title="Repricing rules"
        meta={<span className="font-sans text-[13px]">{SUBTITLE}</span>}
        actions={
          <>
            <Button asChild><PlainLink to="/$game/repricing/history" params={{ game }}>History</PlainLink></Button>
            <Button asChild variant="primary"><PlainLink to="." search={dialog.open("new")} state={DIALOG_STATE} resetScroll={false}>+ New rule</PlainLink></Button>
          </>
        }
      />
      <div className="flex flex-wrap items-start gap-4">
        <section aria-label="Rules" className="flex min-w-0 flex-[999_1_560px] flex-col gap-2.5">
          <p className="m-0 text-[12.5px] text-muted-foreground">
            Rules run top to bottom; the first rule that matches a listing sets its price. Floors always apply last.
          </p>
          <ol className="m-0 flex list-none flex-col gap-2.5 p-0">
            {list.map((r, i) => <RuleCard key={r.id} rule={r} index={i} rules={list} games={games} />)}
          </ol>
          {list.length === 0 && (
            <p className="m-0 rounded-lg border border-line bg-card px-5 py-8 text-center text-[13px] text-muted-foreground">
              No rules yet: prices change only when you edit them.
            </p>
          )}
          <PlainLink to="." search={dialog.open("new")} state={DIALOG_STATE} resetScroll={false}
            className="flex min-h-11 items-center justify-center rounded-lg border border-dashed border-line-hover text-[13px] text-text-3 no-underline hover:text-foreground">
            + Add rule
          </PlainLink>
        </section>
        <PreviewAside />
      </div>
      <RuleDialog />
    </>
  );
}

function RuleCard({ rule: r, index, rules, games }: { rule: Rule; index: number; rules: Rule[]; games?: Game[] }) {
  const dialog = useDialogParam("rule");
  const toggle = useAction(() => updateRule(r.id, r.draft ? { enabled: true, draft: false } : { enabled: !r.enabled }));
  const reorder = useAction((ids: number[]) => reorderRules(ids));
  const remove = useAction(() => deleteRule(r.id));
  const on = r.enabled && !r.draft;
  const busy = toggle.isPending || reorder.isPending || remove.isPending;

  function move(by: -1 | 1) {
    const ids = rules.map((x) => x.id);
    [ids[index], ids[index + by]] = [ids[index + by], ids[index]];
    reorder.mutate(ids);
  }

  return (
    <li aria-label={r.name} data-state={r.draft ? "draft" : on ? "on" : "off"}
      className={cn("flex items-start gap-3.5 rounded-lg border border-line bg-card px-4 py-3.5", !on && "opacity-70")}>
      <span className="w-[18px] pt-0.5 font-mono text-xs text-muted-foreground">{index + 1}</span>
      <div className="flex min-w-0 flex-grow flex-col gap-2">
        <div className="flex flex-wrap items-center gap-2">
          <span className="text-sm font-semibold">{r.name}</span>
          {r.markets === "all" ? (
            <span className="rounded-sm border border-line-hover px-[7px] py-px text-[11.5px] font-semibold whitespace-nowrap text-text-3">All markets</span>
          ) : (
            <MarketBadge market={r.markets} full />
          )}
          <StatusPill tone={KIND_TONE[r.kind]}>{KIND_LABEL[r.kind]}</StatusPill>
        </div>
        <div className="flex flex-wrap items-center gap-1.5 text-[12.5px]" aria-label="Rule">
          <span className="text-muted-foreground">If</span>
          {(r.conditions.length ? r.conditions.map((c) => conditionText(c, games)) : ["any listing"]).map((text, i) => (
            <span key={i} data-slot="condition" className="rounded-sm bg-muted px-[7px] py-[3px]">{text}</span>
          ))}
          <span className="text-muted-foreground">then</span>
          <span data-slot="then" className="rounded-sm bg-brand-bg px-[7px] py-[3px] font-medium text-brand">{thenText(r)}</span>
        </div>
        <span className="text-xs text-muted-foreground">{statsText(r)}</span>
      </div>
      <div className="flex flex-none flex-wrap items-center justify-end gap-1">
        <label className="mr-1 flex min-h-11 items-center gap-2 text-[12.5px] text-text-3">
          <Switch label={`Rule ${r.name} on`} checked={on} disabled={busy} onChange={() => toggle.mutate()} />
          {r.draft ? "Draft" : on ? "On" : "Off"}
        </label>
        <Button variant="ghost" size="icon" className={ICON_BUTTON} aria-label={`Move ${r.name} up`}
          disabled={busy || index === 0} onClick={() => move(-1)}>
          <Arrow up />
        </Button>
        <Button variant="ghost" size="icon" className={ICON_BUTTON} aria-label={`Move ${r.name} down`}
          disabled={busy || index === rules.length - 1} onClick={() => move(1)}>
          <Arrow />
        </Button>
        <Button asChild variant="ghost" size="icon" className={ICON_BUTTON}>
          <PlainLink to="." search={dialog.open(r.id)} state={DIALOG_STATE} resetScroll={false} aria-label={`Edit ${r.name}`}>
            <PencilIcon />
          </PlainLink>
        </Button>
        <Button variant="ghost" size="icon" className={cn(ICON_BUTTON, "hover:text-danger")} aria-label={`Delete ${r.name}`}
          disabled={busy} onClick={() => window.confirm(`Delete the rule "${r.name}"?`) && remove.mutate()}>
          <TrashIcon />
        </Button>
      </div>
    </li>
  );
}

function Arrow({ up = false }: { up?: boolean }) {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
      <path d={up ? "M6 15l6-6 6 6" : "M6 9l6 6 6-6"} />
    </svg>
  );
}

const TONE_TEXT = "data-[tone=ok]:text-ok data-[tone=bad]:text-danger";

/** The aside: what a run would change now (totals, the biggest changes), Full preview and Run now. */
function PreviewAside() {
  const game = useGame();
  const preview = useQuery({ queryKey: ["repricing", "preview", ""], queryFn: () => getPreview() });
  const run = useAction(() => runRepricing());
  const p = preview.data;

  return (
    <aside aria-labelledby="preview-title" className="flex min-w-0 flex-[1_1_340px] flex-col rounded-lg border border-line bg-card">
      <div className="flex flex-col gap-1 border-b border-line p-4">
        <h2 id="preview-title" className="m-0 text-sm font-semibold">Preview</h2>
        <span className="text-[12.5px] text-muted-foreground">
          Runs when you press Run now, and on each market at every sync, once its prices are read.
        </span>
      </div>
      {p ? <PreviewBody p={p} /> : (
        <p className="m-0 px-4 py-6 text-[13px] text-muted-foreground">
          {preview.error ? "The preview could not be computed." : "Working out the changes…"}
        </p>
      )}
      <div className="flex gap-2 px-4 pt-3.5 pb-4">
        <Button asChild className="min-h-10 flex-1 text-[13px]"><PlainLink to="/$game/repricing/preview" params={{ game }}>Full preview</PlainLink></Button>
        <Button variant="primary" className="min-h-10 flex-1 text-[13px]" disabled={run.isPending} onClick={() => run.mutate()}>
          {run.isPending ? "Running…" : "Run now"}
        </Button>
      </div>
    </aside>
  );
}

function PreviewBody({ p }: { p: RepricingPreview }) {
  const t = p.totals;
  const byMarket = MARKETS.map((m) => `${intcomma(t.by_market[m] ?? 0)} on ${marketName(m)}`).join(", ");
  return (
    <>
      <dl aria-label="Preview totals" className="m-0 grid grid-cols-2 gap-3 border-b border-line px-4 py-3.5">
        <Total label="Prices to change" value={intcomma(t.changes)} />
        <Total label="Raised" value={intcomma(t.raised)} tone="ok" />
        <Total label="Lowered" value={intcomma(t.lowered)} tone="bad" />
        <Total label="Stock value" value={signedEuro(t.value_delta)} tone={deltaTone(t.value_delta)} />
        <span className="col-span-full text-xs text-muted-foreground">
          {byMarket}
          {t.blocked > 0 && ` · ${intcomma(t.blocked)} price ${pluralize(t.blocked, "drop", "drops")} held by floors`}
        </span>
      </dl>
      <h3 className="mx-4 mt-3 mb-1 text-xs font-semibold tracking-[.05em] text-text-3 uppercase">Biggest changes</h3>
      {p.biggest.length ? (
        <ul aria-label="Biggest changes" className="m-0 flex list-none flex-col px-4 py-0">
          {p.biggest.map((c) => (
            <li key={`${c.listing_id}-${c.market}`} className="flex items-center gap-2.5 border-b border-line py-2 text-[13px] last:border-b-0">
              <MarketBadge market={c.market} />
              <span className="min-w-0 flex-grow truncate">
                {c.name} · {c.set_code} {c.condition}{c.foil && " foil"}
              </span>
              <s className="font-mono text-muted-foreground">{euro(c.from, 2)}</s>
              <span data-tone={Number(c.to) > Number(c.from) ? "ok" : "bad"} className={cn("font-mono font-medium", TONE_TEXT)}>
                {euro(c.to, 2)}
              </span>
            </li>
          ))}
        </ul>
      ) : (
        <p className="m-0 px-4 py-2 text-[13px] text-muted-foreground">No price would change now.</p>
      )}
    </>
  );
}

function Total({ label, value, tone }: { label: string; value: string; tone?: "ok" | "bad" }) {
  return (
    <div className="flex flex-col gap-0.5">
      <dt className="text-[11px] font-semibold tracking-[.05em] text-muted-foreground uppercase">{label}</dt>
      <dd data-tone={tone} className={cn("m-0 font-mono text-lg font-medium tabular-nums", TONE_TEXT)}>{value}</dd>
    </div>
  );
}

const previewRoute = getRouteApi("/_app/$game/repricing/preview");

/** `/<game>/repricing/preview`: the whole dry run, paged, by market. */
export function RepricingPreviewPage() {
  const game = useGame();
  useDocumentTitle("Repricing preview");
  const params = toParams(previewRoute.useSearch());
  const preview = useQuery({
    queryKey: ["repricing", "preview", params.toString()], queryFn: () => getPreview(params), placeholderData: (prev) => prev,
  });
  const run = useAction(() => runRepricing(), { navigateTo: { to: "/$game/repricing", params: { game } } });
  if (!preview.data) return <PageState error={preview.error} />;
  const p = preview.data;

  return (
    <>
      <PageHead eyebrow={<BackToRules />} title="Full preview"
        meta={<span className="font-sans text-[13px]">
          What Run now would change: {intcomma(p.totals.changes)} {pluralize(p.totals.changes, "price", "prices")}
          {" "}({intcomma(p.totals.raised)} up, {intcomma(p.totals.lowered)} down, stock value {signedEuro(p.totals.value_delta)}).
        </span>}
        actions={
          <Button variant="primary" disabled={run.isPending} onClick={() => run.mutate()}>{run.isPending ? "Running…" : "Run now"}</Button>
        } />
      <div className="flex flex-col gap-3">
        <ChangesTable label="Price changes" changes={p.results} />
        <TableFoot>
          <span>Showing {intcomma(p.results.length)} of {intcomma(p.count)}</span>
          <Pager page={p.page} numPages={p.num_pages} />
        </TableFoot>
      </div>
    </>
  );
}
