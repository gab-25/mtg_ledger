import { useQuery } from "@tanstack/react-query";
import { useRef, useState, type FormEvent, type ReactNode } from "react";
import { getRouteApi, useNavigate } from "@tanstack/react-router";
import { PlainLink } from "@/router/PlainLink";
import type { ColumnDef } from "@tanstack/react-table";
import { LOT_STATUSES, type PurchasesSearch } from "@/router/schemas";
import { toParams, withFilter } from "@/router/search";
import { fieldErrors, useAction } from "../actions";
import {
  deleteAttachment, deletePurchase, getPurchase, getPurchases, listLot, updatePurchase, uploadAttachment,
  type LotDetail, type LotRow, type LotStatus, type Purchases, type PurchaseType,
} from "../api/purchases";
import DataTable, { TableFoot, type FilterSpec } from "../components/DataTable";
import { ChoiceSelect, Errors } from "../components/Field";
import { PageHead } from "../components/Header";
import MarketBadge, { marketName, type Market } from "../components/MarketBadge";
import PageState from "../components/PageState";
import Pager from "../components/Pager";
import StatusPill, { tabClass, type Tone } from "../components/StatusPill";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Label } from "@/components/ui/label";
import { NUM } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { dateLong, euro, intcomma, pluralize } from "../format";
import { useShownGame } from "../game";
import { DIALOG_STATE, useDialogParam } from "../hooks/useDialogParam";
import { useDocumentTitle } from "../hooks/useDocumentTitle";
import { useMe } from "../hooks/useMe";
import PurchaseDialog, { PAID_BY_LABEL } from "./PurchaseDialog";

/* ---------------------------------------------------------------- vocabulary shared with the dialog */

/** The type as the table's second line and the aside say it. */
export const TYPE_LABEL: Record<PurchaseType, string> = {
  collection: "Collection buy", buylist: "Buylist", restock: "Restock", trade_in: "Trade-in",
};

export const STATUS: Record<LotStatus, { tone: Tone; label: string }> = {
  in_post: { tone: "off", label: "In the post" },
  received: { tone: "off", label: "Received" },
  grading: { tone: "warn", label: "Grading" },
  listing: { tone: "info", label: "Listing" },
  done: { tone: "ok", label: "Done" },
};

const DASH = "—";

function Pill({ status }: { status: LotStatus }) {
  return <StatusPill tone={STATUS[status].tone}>{STATUS[status].label}</StatusPill>;
}

const sourceOf = (l: LotRow) => [TYPE_LABEL[l.type], l.where].filter(Boolean).join(" · ");
const cardsOf = (l: LotRow) => (l.cards === null ? DASH : intcomma(l.cards));

/**
 * Purchases (Purchases.dc.html): the lots bought (collections, buylist, restocks, trade-ins) and what was paid; the
 * aside follows the selected lot from sorting to listing. New lots open in
 * ModalNewPurchase (`?purchase=new`). Buylist offers and prices are not there yet.
 */
export default function PurchasesPage() {
  useDocumentTitle("Purchases");
  return (
    <>
      <DesktopPurchases />
      <PurchaseDialog />
    </>
  );
}

const SUBTITLE = "Collections, buylist buys and restocks: what you paid, and how far along they are.";

const route = getRouteApi("/_app/$game/purchases");
/** Where the page's links start from: `to="."` is the Purchases with another query. */
const FROM = "/$game/purchases";

function DesktopPurchases() {
  const search = route.useSearch();
  const navigate = useNavigate({ from: FROM });
  const dialog = useDialogParam("purchase");
  const selected = search.lot ?? null;
  const { lot: _lot, purchase: _purchase, ...filters } = search;
  const params = toParams(filters);
  const query = useQuery({
    queryKey: ["purchases", params.toString()], queryFn: () => getPurchases(params),
    placeholderData: (prev) => prev,
  });
  if (!query.data) return <PageState error={query.error} />;
  const data = query.data;
  const select = (id: number | null) =>
    void navigate({ to: ".", search: (prev) => ({ ...prev, lot: id ?? undefined }), replace: true });

  return (
    <>
      <PageHead
        title="Purchases"
        meta={<span className="font-sans text-[13px]">{SUBTITLE}</span>}
        actions={<Button asChild variant="primary"><PlainLink to="." search={dialog.open("new")} state={DIALOG_STATE} resetScroll={false}>+ New purchase</PlainLink></Button>}
      />
      <Kpis data={data} />

      <nav className="flex flex-wrap gap-1 border-b border-line" aria-label="Lot status">
        {data.tabs.map((t) => (
          <PlainLink
            key={t.key}
            from={FROM}
            to="."
            search={withFilter<PurchasesSearch>({ tab: t.key, lot: undefined })(search)}
            current={t.key === data.tab ? "true" : false}
            className={cn(tabClass(t.key === data.tab), "flex-none whitespace-nowrap")}
          >
            {t.label}{" "}
            <span className="font-mono text-[11px] text-muted-foreground tabular-nums">{intcomma(t.count)}</span>
          </PlainLink>
        ))}
      </nav>

      <div className="flex flex-wrap items-start gap-4">
        <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-3">
          <LotTable lots={data.results} selected={selected} select={select} />
          <TableFoot>
            <span>Showing {intcomma(data.results.length)} of {intcomma(data.count)}</span>
            <Pager page={data.page} numPages={data.num_pages} />
          </TableFoot>
        </div>
        <aside aria-label="Lot detail" className="flex min-w-0 flex-[1_1_340px] flex-col overflow-hidden rounded-lg border border-line bg-card">
          {selected ? (
            <LotAside key={selected} id={selected} onDeleted={() => select(null)} />
          ) : (
            <p className="m-0 px-5 py-10 text-center text-[13px] text-muted-foreground">Select a lot to see its detail.</p>
          )}
        </aside>
      </div>
    </>
  );
}

function Kpis({ data }: { data: Purchases }) {
  const k = data.kpis;
  return (
    <section aria-label="Purchase figures" className="grid grid-cols-1 gap-px overflow-hidden rounded-lg border border-line bg-line min-[700px]:grid-cols-2">
      <Kpi label="Spent · 30d" value={euro(k.spent_30d, 0)}
        sub={`${intcomma(k.lots_30d)} lot${pluralize(k.lots_30d)}, ${intcomma(k.cards_30d)} card${pluralize(k.cards_30d)}`} />
      <Kpi label="Waiting to process" value={`${intcomma(k.waiting)} lot${pluralize(k.waiting)}`}
        sub={`${intcomma(k.waiting_cards)} card${pluralize(k.waiting_cards)} not yet graded`}
        tone={k.waiting > 0 ? "warn" : undefined} />
    </section>
  );
}

function Kpi({ label, value, sub, tone }: { label: string; value: string; sub: string; tone?: "warn" }) {
  return (
    <div className="flex flex-col gap-1 bg-card px-4 py-3.5">
      <span className="text-[11px] font-semibold tracking-[.05em] text-muted-foreground uppercase">{label}</span>
      <span className="font-mono text-xl font-medium tabular-nums">{value}</span>
      <span data-tone={tone} className={cn("text-xs text-muted-foreground", tone === "warn" && "text-warn")}>
        {sub}
      </span>
    </div>
  );
}

const STATUS_FILTER: FilterSpec = {
  kind: "enum", param: "status", label: "Status", options: LOT_STATUSES.map((value) => ({ value, label: STATUS[value].label })),
};

const columns = (select: (id: number) => void): ColumnDef<LotRow>[] => [
  {
    id: "code", header: "Lot", meta: { sort: "code", filters: [{ kind: "text", param: "code", label: "Lot" }], className: "font-mono font-medium whitespace-nowrap" },
    cell: ({ row: { original: l } }) => (
      <button type="button" className="cursor-pointer border-0 bg-transparent p-0 font-mono font-medium text-foreground hover:text-brand"
        onClick={(e) => { e.stopPropagation(); select(l.id); }}>
        {l.code}
      </button>
    ),
  },
  {
    id: "seller", header: "Seller", meta: { sort: "seller", filters: [{ kind: "text", param: "seller", label: "Seller" }], className: "whitespace-nowrap" },
    cell: ({ row: { original: l } }) => (
      <>
        {l.seller || DASH}
        <br />
        <span className="text-[11.5px] text-muted-foreground">{sourceOf(l)}</span>
      </>
    ),
  },
  {
    id: "bought", header: "Bought", meta: { sort: "bought", filters: [{ kind: "dates", param: "bought", label: "Bought" }], className: "text-[12.5px] whitespace-nowrap text-text-3" },
    cell: ({ row: { original: l } }) => dateLong(l.bought_on) || DASH,
  },
  {
    id: "cards", header: "Cards", meta: { sort: "cards", filters: [{ kind: "range", param: "cards", label: "Cards" }], align: "right", className: NUM },
    cell: ({ row: { original: l } }) => cardsOf(l),
  },
  {
    id: "paid", header: "Paid", meta: { sort: "paid", filters: [{ kind: "range", param: "paid", label: "Paid" }], align: "right", className: NUM },
    cell: ({ row: { original: l } }) => euro(l.price_paid, 2),
  },
  { id: "status", header: "Status", meta: { filters: [STATUS_FILTER] }, cell: ({ row: { original: l } }) => <Pill status={l.status} /> },
];

function LotTable({ lots, selected, select }: { lots: LotRow[]; selected: number | null; select: (id: number) => void }) {
  return (
    <section aria-label="Lots" className="overflow-auto rounded-lg border border-line bg-card">
      <DataTable className="min-w-[600px] text-[13px] [&_td:not([colspan])]:py-2.5" framed={false} columns={columns(select)} data={lots} getRowId={(l) => String(l.id)}
        empty="No lots here."
        rowProps={(l) => ({
          "aria-selected": l.id === selected,
          className: "cursor-pointer aria-selected:bg-brand-bg aria-selected:shadow-[inset_3px_0_0_var(--color-primary)]",
          onClick: () => select(l.id),
        })} />
    </section>
  );
}

/* ---------------------------------------------------------------- the aside */

const STATUS_OPTIONS = (Object.keys(STATUS) as LotStatus[]).map((s) => [s, STATUS[s].label] as [string, string]);

function LotAside({ id, onDeleted }: { id: number; onDeleted: () => void }) {
  const query = useQuery({ queryKey: ["purchases", "detail", id], queryFn: () => getPurchase(id) });
  if (!query.data) {
    return <p className="m-0 px-5 py-10 text-center text-[13px] text-muted-foreground">{query.error ? query.error.message : "Loading…"}</p>;
  }
  return <LotDetailView lot={query.data} onDeleted={onDeleted} />;
}

function LotDetailView({ lot, onDeleted }: { lot: LotDetail; onDeleted: () => void }) {
  const game = useShownGame();
  const save = useAction((changes: Parameters<typeof updatePurchase>[1]) => updatePurchase(lot.id, changes));
  const remove = useAction(() => deletePurchase(lot.id));
  const [listing, setListing] = useState(false);
  const p = lot.progress;
  const busy = save.isPending || remove.isPending;
  const where = [lot.seller, lot.where].filter(Boolean).join(", ");

  return (
    <>
      <div className="flex flex-col gap-1.5 border-b border-line p-4">
        <div className="flex items-baseline justify-between gap-2">
          <h2 className="m-0 font-mono text-base font-semibold">{lot.code}</h2>
          <Pill status={lot.status} />
        </div>
        <span className="text-[13px]">{[TYPE_LABEL[lot.type], where].filter(Boolean).join(" · ")}</span>
        <span className="text-[12.5px] text-muted-foreground">
          Paid {euro(lot.price_paid, 2)} by {PAID_BY_LABEL[lot.paid_by].toLowerCase()}
          {lot.bought_on && ` · ${dateLong(lot.bought_on)}`}
        </span>
        {lot.next_step && <span className="text-[12.5px] text-muted-foreground">Next: {lot.next_step}</span>}
      </div>

      <div className="flex flex-col gap-3 border-b border-line px-4 py-3.5">
        <Progress label="Sorted" value={p.sorted} total={p.total} />
        <Progress label="Graded" value={p.graded} total={p.total} />
        <Progress label="Priced" value={p.priced} total={p.total} />
        <Progress label="Listed" value={p.listed} total={p.total} />
      </div>

      <Attachments lot={lot} />
      <Notes lot={lot} />

      <div className="flex flex-col gap-1.5 border-b border-line px-4 py-3.5">
        <Label htmlFor={`lot-status-${lot.id}`}>Status</Label>
        <ChoiceSelect id={`lot-status-${lot.id}`} value={lot.status} options={STATUS_OPTIONS}
          onChange={(v) => save.mutate({ status: v as LotStatus })} />
        <Errors errors={fieldErrors(save.error, "status")} />
      </div>

      <div className="flex flex-col gap-2 p-4">
        <div className="flex gap-2">
          <Button asChild className="min-h-10 flex-1 text-[13px]">
            <PlainLink to="/$game/inventory" params={{ game }} search={{ lot: lot.code }}>Open lot</PlainLink>
          </Button>
          <Button variant="primary" className="min-h-10 flex-1 text-[13px]" disabled={lot.unlisted === 0 || busy}
            aria-expanded={listing} onClick={() => setListing((o) => !o)}>
            List {intcomma(lot.unlisted)} card{pluralize(lot.unlisted)}
          </Button>
        </div>
        {listing && <ListForm lot={lot} onDone={() => setListing(false)} />}
        <div className="flex gap-2">
          <Button variant="danger" className="min-h-10 flex-1 text-[13px]" disabled={busy}
            onClick={() =>
              window.confirm(`Delete lot ${lot.code}? Its cards stay in the inventory, without a lot.`)
              && remove.mutate(undefined, { onSuccess: onDeleted })}>
            Delete lot
          </Button>
        </div>
      </div>
    </>
  );
}

function Progress({ label, value, total }: { label: string; value: number; total: number }) {
  const pct = total > 0 ? Math.min(100, Math.round((value / total) * 100)) : 0;
  const full = total > 0 && value >= total;
  return (
    <div className="flex flex-col gap-[5px]">
      <div className="flex justify-between text-[12.5px]">
        <span>{label}</span>
        <span className="font-mono text-muted-foreground tabular-nums">{intcomma(value)} / {intcomma(total)}</span>
      </div>
      <div role="progressbar" aria-label={label} aria-valuemin={0} aria-valuemax={total} aria-valuenow={value}
        data-tone={full ? "ok" : "info"} className="h-1.5 rounded-[3px] bg-muted">
        <div className={cn("h-full rounded-[3px]", full ? "bg-ok" : "bg-primary")} style={{ width: `${pct}%` }} />
      </div>
    </div>
  );
}

/** "List N cards": on which markets, then the server lists the unlisted items at the rules' prices. */
function ListForm({ lot, onDone }: { lot: LotDetail; onDone: () => void }) {
  const { data: me } = useMe();
  const connected = (me?.markets ?? []).filter((m) => m.connected).map((m) => m.code);
  const [markets, setMarkets] = useState<Market[]>(connected.length ? connected : ["cm", "ct"]);
  const list = useAction((chosen: Market[]) => listLot(lot.id, chosen));
  const toggle = (m: Market, on: boolean) => setMarkets((all) => (on ? [...all.filter((x) => x !== m), m] : all.filter((x) => x !== m)));

  function submit(e: FormEvent) {
    e.preventDefault();
    if (markets.length) list.mutate(markets, { onSuccess: onDone });
  }

  return (
    <form onSubmit={submit} aria-label="List the lot" className="flex flex-col gap-2.5 rounded-md bg-muted px-3 py-2.5">
      <span className="text-[12.5px] text-muted-foreground">
        At the price your rules set, or priced at the next sync from the market; they go live at the next sync.
      </span>
      <div className="flex flex-wrap gap-4">
        {(["cm", "ct"] as Market[]).map((m) => (
          <div key={m} className="flex items-center gap-2">
            <Checkbox id={`list-${lot.id}-${m}`} checked={markets.includes(m)} onCheckedChange={(v) => toggle(m, v === true)} />
            <Label htmlFor={`list-${lot.id}-${m}`} className="flex items-center gap-1.5">
              <MarketBadge market={m} /> {marketName(m)}
            </Label>
          </div>
        ))}
      </div>
      <Errors errors={fieldErrors(list.error, "markets")} />
      <Button type="submit" variant="primary" size="sm" className="self-start" disabled={!markets.length || list.isPending}>
        List {intcomma(lot.unlisted)} card{pluralize(lot.unlisted)}
      </Button>
    </form>
  );
}

function Attachments({ lot }: { lot: LotDetail }) {
  const input = useRef<HTMLInputElement>(null);
  const upload = useAction((file: File) => uploadAttachment(lot.id, file));
  const remove = useAction((attachmentId: number) => deleteAttachment(lot.id, attachmentId));
  return (
    <Section title="Receipts and photos" id={`attachments-${lot.id}`}>
      {lot.attachments.length > 0 ? (
        <ul className="m-0 flex list-none flex-col gap-1 p-0">
          {lot.attachments.map((a) => (
            <li key={a.id} className="flex items-center gap-2 text-[13px]">
              <a href={a.url} target="_blank" rel="noreferrer" className="min-w-0 flex-1 truncate">{a.name}</a>
              <Button variant="ghost" size="sm" aria-label={`Remove ${a.name}`} disabled={remove.isPending}
                onClick={() => window.confirm(`Remove ${a.name}?`) && remove.mutate(a.id)}>
                Remove
              </Button>
            </li>
          ))}
        </ul>
      ) : (
        <span className="text-[12.5px] text-muted-foreground">None yet.</span>
      )}
      <input ref={input} type="file" accept="application/pdf,image/*" className="hidden" aria-label="Attachment file"
        onChange={(e) => {
          const file = e.target.files?.[0];
          e.target.value = "";
          if (file) upload.mutate(file);
        }} />
      <Errors errors={fieldErrors(upload.error, "file")} />
      <Button size="sm" className="self-start" disabled={upload.isPending} onClick={() => input.current?.click()}>
        {upload.isPending ? "Uploading…" : "Upload"}
      </Button>
    </Section>
  );
}

function Notes({ lot }: { lot: LotDetail }) {
  const [notes, setNotes] = useState(lot.notes);
  const save = useAction((value: string) => updatePurchase(lot.id, { notes: value }));
  const id = `lot-notes-${lot.id}`;
  return (
    <Section title="Notes" id={`${id}-title`}>
      <form className="flex flex-col gap-2" onSubmit={(e) => { e.preventDefault(); save.mutate(notes.trim()); }}>
        <label htmlFor={id} className="sr-only">Notes</label>
        <textarea id={id} rows={3} value={notes} onChange={(e) => setNotes(e.target.value)}
          className="rounded-md border border-line-2 bg-background px-3 py-2 font-sans text-[13px] text-foreground focus-visible:outline-2 focus-visible:outline-ring" />
        <Errors errors={fieldErrors(save.error, "notes")} />
        {notes.trim() !== lot.notes && (
          <Button type="submit" size="sm" className="self-start" disabled={save.isPending}>Save notes</Button>
        )}
      </form>
    </Section>
  );
}

function Section({ title, id, children }: { title: string; id: string; children: ReactNode }) {
  return (
    <section aria-labelledby={id} className="flex flex-col gap-2 border-b border-line px-4 py-3.5">
      <h3 id={id} className="m-0 text-[11px] font-semibold tracking-[.05em] text-muted-foreground uppercase">{title}</h3>
      {children}
    </section>
  );
}

/* ---------------------------------------------------------------- phone */
