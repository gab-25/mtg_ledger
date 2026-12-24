import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { fieldErrors } from "../actions";
import { ApiError } from "../api/client";
import { getChoices } from "../api/collection";
import {
  deleteListing, getListing, saveListing, type ListingDetail, type ListingFields, type ListingMarketPrice, type Market,
  type MarketIssue, type MarketListing,
} from "../api/sale";
import Field, { ChoiceSelect, Errors } from "../components/Field";
import MarketBadge, { marketName } from "../components/MarketBadge";
import MarketPrices, { type MarketReading } from "../components/MarketPrices";
import type { Msg } from "../api/types";
import StatusPill, { type Tone } from "../components/StatusPill";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { BUTTON_GROUP, EMPTY, HINT } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { pluralize } from "../format";
import { useMoveToGame } from "../game";
import { useNotify } from "../notifications";
import { useDialogParam } from "../hooks/useDialogParam";
import { MARKETS } from "./MarketFilter";
import MarketProduct from "./MarketProduct";

/** `?sell=<pk>`: the listings of a collection item (one per market), created or changed in a dialog (was /sale/<pk>/). */
export default function ListingDialog() {
  const { pk, close } = useDialogParam("sell");
  return (
    <Dialog open={pk !== null} onOpenChange={(open) => !open && close()}>
      {pk !== null && <ListingContent key={pk} itemPk={pk} close={close} />}
    </Dialog>
  );
}

function ListingContent({ itemPk, close }: { itemPk: number; close: () => void }) {
  const detail = useQuery({ queryKey: ["listing", itemPk], queryFn: () => getListing(itemPk) });
  const choices = useQuery({ queryKey: ["choices"], queryFn: getChoices });
  useMoveToGame(detail.data?.game);
  const error = detail.error ?? choices.error;
  const item = detail.data?.item;
  return (
    <DialogContent
      title={item?.name ?? "Listing"}
      description={item && <span className="font-mono text-xs">{item.set_code} · {item.condition} · {item.language}{item.foil && " · FOIL"} · {item.quantity} owned</span>}
    >
      {error ? (
        <LoadError message={error.message} close={close} />
      ) : !detail.isFetchedAfterMount || !detail.data || !choices.data ? (
        // A cached copy may predate a save or a price match: the form starts from this visit's fetch only.
        <p className={cn(EMPTY, "py-6")}>Loading…</p>
      ) : (
        <ListingForm detail={detail.data} statuses={choices.data.listing_statuses} close={close} />
      )}
    </DialogContent>
  );
}

/** A dialog whose data didn't load: the error and a way out. */
export function LoadError({ message, close }: { message: string; close: () => void }) {
  return (
    <>
      <Errors errors={[message]} />
      <div className={BUTTON_GROUP}><Button type="button" variant="ghost" onClick={close}>Cancel</Button></div>
    </>
  );
}

/** A failure other than a field error goes to the page banner, hidden behind the dialog: repeat it inside. */
export function failureOf(error: Error | null) {
  return error && !(error instanceof ApiError && error.fields) ? [error.message] : undefined;
}

/** A listing's market price as MarketPrices readings: none when never read (a dash), else its one reading. */
export function readingsOf(l: ListingMarketPrice & { market: Market }): MarketReading[] {
  if (l.market_price_at === null) return [];
  return [{ market: l.market, price: l.market_price, offers: l.market_offers, at: l.market_price_at }];
}

/** Why the extension found no product or price on the market at the last sync, with the closest products it saw:
 * what to compare with the card, to fix its market link or set the price by hand. */
function IssueNote({ market, issue, fixable }: { market: Market; issue: MarketIssue; fixable: boolean }) {
  const name = marketName(market);
  return (
    <div role="alert" data-variant="warn" className="m-0 flex flex-col gap-1.5 rounded-md bg-warn-bg px-3 py-2 text-[13px] text-warn">
      <p className="m-0">Not found on {name}: {issue.text}</p>
      {fixable && <p className="m-0">Paste the right product’s URL in Market product below.</p>}
      {issue.candidates.length > 0 && (
        <>
          <p className="m-0 text-muted-foreground">Closest on {name}:</p>
          <ul className="m-0 flex list-none flex-col gap-0.5 p-0">
            {issue.candidates.map((c, i) => (
              <li key={i} className="text-foreground">
                {c.name}
                <span className="text-muted-foreground">
                  {c.expansion && ` · ${c.expansion}`}{c.number && ` · #${c.number}`}{c.id !== null && ` · id ${c.id}`}
                </span>
              </li>
            ))}
          </ul>
        </>
      )}
    </div>
  );
}

/** When the listing reaches the market, by its saved state (not the status being chosen). */
function note(listing: MarketListing | null, market: Market) {
  const name = marketName(market);
  if (!listing) return `The listing is queued as “To publish”: it goes to ${name} at the next sync.`;
  if (listing.status === "to_publish") return `Not on ${name} yet: it goes there at the next sync.`;
  if (listing.status === "published") return `Changes to a published listing are queued as “To publish” until the next sync with ${name}.`;
  return null;
}

/** The saved listing status as a pill (the tones of the Listings page). */
const STATUS_TONES: Record<string, Tone> = { published: "ok", to_publish: "warn", paused: "off", error: "bad", sold: "off" };

type Fields = Omit<ListingFields, "market">;

/** A market's unsaved change: its listing's fields being edited (or a new listing's, `adding`), or its listing to
 * remove. Nothing reaches the server before Save. */
type Draft = { fields: Fields; adding?: boolean; removing?: boolean };

/** The fields a market's section starts from: its listing's, else a new listing's: the copies owned (they are shared
 * by the markets), at the other market's price, else none (the next sync prices it from the market). */
function startFields(detail: ListingDetail, market: Market): Fields {
  const listing = detail.listings.find((l) => l.market === market);
  if (listing) return { quantity: String(listing.quantity), price: listing.price ?? "", status: listing.status };
  const other = detail.listings.find((l) => l.market !== market);
  return { quantity: String(other?.quantity ?? detail.item.quantity), price: other?.price ?? "", status: "to_publish" };
}

const sameFields = (a: Fields, b: Fields) => a.quantity === b.quantity && a.price === b.price && a.status === b.status;

/** What Save does on a market: save its listing, remove it, or nothing. */
function changeOf(detail: ListingDetail, market: Market, draft: Draft | undefined): "save" | "remove" | null {
  if (!draft) return null;
  const listed = detail.listings.some((l) => l.market === market);
  if (draft.removing) return listed ? "remove" : null;
  if (draft.adding) return "save";
  return listed && !sameFields(draft.fields, startFields(detail, market)) ? "save" : null;
}

type FormProps = { detail: ListingDetail; statuses: [string, string][]; close: () => void };

/**
 * ledger/listing_form.html, one section per market: the item's listing there, or a button to list it there. One Save
 * applies every market's change (saved listings and removals, one request each); the dialog closes when all of them
 * succeed, else stays open with each failure in its market's section (the others saved).
 */
function ListingForm({ detail, statuses, close }: FormProps) {
  const notify = useNotify();
  const queryClient = useQueryClient();
  const [drafts, setDrafts] = useState<Partial<Record<Market, Draft>>>({});
  const [errors, setErrors] = useState<Partial<Record<Market, Error>>>({});
  const [pending, setPending] = useState(false);
  const changes = MARKETS.flatMap((m) => {
    const change = changeOf(detail, m, drafts[m]);
    return change ? [{ market: m, change }] : [];
  });
  const removals = changes.filter((c) => c.change === "remove").length;

  async function submit(e: FormEvent) {
    e.preventDefault();
    setPending(true);
    const messages: Msg[] = [];
    const failed: Partial<Record<Market, Error>> = {};
    for (const { market, change } of changes) {
      try {
        const done = change === "remove"
          ? await deleteListing(detail.item.id, market)
          : await saveListing(detail.item.id, { market, ...drafts[market]!.fields });
        messages.push(...done.messages);
        setDrafts((d) => ({ ...d, [market]: undefined }));
      } catch (err) {
        failed[market] = err instanceof Error ? err : new Error(String(err));
      }
    }
    setErrors(failed);
    const ok = Object.keys(failed).length === 0;
    notify(messages, { afterNavigation: ok });
    if (ok) close();
    // Every query reloads (lists, sidebar counters); the dialog's own listing too when it stays open.
    await queryClient.invalidateQueries();
    setPending(false);
  }

  return (
    <form method="post" className="flex flex-col gap-4" onSubmit={submit}>
      {MARKETS.map((m) => (
        <MarketSection key={m} market={m} detail={detail} statuses={statuses} error={errors[m] ?? null}
          draft={drafts[m]} setDraft={(draft) => setDrafts((d) => ({ ...d, [m]: draft }))} />
      ))}
      <div className="flex justify-end gap-3 border-t border-line pt-4">
        <Button type="button" variant="ghost" onClick={close}>Cancel</Button>
        <Button type="submit" variant="primary" disabled={pending || changes.length === 0} className="font-semibold">
          {removals ? `Save and remove ${removals} ${pluralize(removals, "listing", "listings")}` : "Save"}
        </Button>
      </div>
    </form>
  );
}

type SectionProps = {
  market: Market;
  detail: ListingDetail;
  statuses: [string, string][];
  draft: Draft | undefined;
  setDraft: (draft: Draft | undefined) => void;
  /** The last Save's failure on this market. */
  error: Error | null;
};

function MarketSection({ market, detail, statuses, draft, setDraft, error }: SectionProps) {
  const listing = detail.listings.find((l) => l.market === market) ?? null;
  const name = marketName(market);
  const fields = draft?.fields ?? startFields(detail, market);
  const errors = (field: string) => fieldErrors(error, field);
  const set = (field: "quantity" | "price" | "status") => (value: string) =>
    setDraft({ ...draft, fields: { ...fields, [field]: value } });
  const id = (field: string) => `sell_${market}_${field}`;

  const current = listing ? statuses.find(([value]) => value === listing.status)?.[1] ?? listing.status : undefined;
  const removing = listing !== null && draft?.removing === true;
  const open = (listing !== null || draft?.adding === true) && !removing;
  const hint = note(listing, market);
  // Only a listing not on its market yet may wait without a price (the server refuses it otherwise).
  const unpricedOk = !listing?.market_listing_id;
  return (
    <section aria-label={`${name} listing`} data-removing={removing || undefined}
      className={cn("flex flex-col gap-4 rounded-lg border border-line bg-surface-2 p-4", removing && "border-dashed")}>
      <div className="flex items-center justify-between gap-3">
        <MarketBadge market={market} full />
        {current ? (
          <StatusPill tone={STATUS_TONES[listing!.status] ?? "off"}>{current}</StatusPill>
        ) : !open && (
          <Button type="button" variant="raised" size="sm" onClick={() => setDraft({ fields, adding: true })}>List on {name}</Button>
        )}
      </div>
      {!listing && !open && <p className={cn(HINT, "m-0")}>Not listed on {name}.</p>}
      {listing && (
        <div role="group" aria-labelledby={id("market")} className="flex flex-wrap items-start gap-x-4 gap-y-1 text-[13px]">
          <span id={id("market")} className="font-medium text-muted-foreground">Market price</span>
          <MarketPrices readings={readingsOf(listing)} />
        </div>
      )}
      {listing?.market_issue && <IssueNote market={market} issue={listing.market_issue} fixable={!!listing.market_link} />}
      {listing?.market_link && (
        <MarketProduct itemPk={detail.item.id} market={market} link={listing.market_link} openAtStart={!!listing.market_issue} />
      )}
      {listing?.status === "error" && listing.error_message && !listing.market_issue && (
        <p role="alert" data-variant="error" className="m-0 rounded-md bg-danger-bg px-3 py-2 text-[13px] text-danger-hi">
          Rejected by {name}: {listing.error_message}
        </p>
      )}
      <Errors errors={failureOf(error) ?? errors("non_field_errors")} />
      {removing && (
        <div className="flex flex-wrap items-center justify-between gap-3">
          <p className="m-0 text-[13px] text-danger-hi">Removed from {name} when you save.</p>
          <Button type="button" variant="ghost" size="sm" onClick={() => setDraft({ fields })}>Undo</Button>
        </div>
      )}
      {open && (
        <>
          <div className="grid grid-cols-2 gap-3.5 min-[480px]:grid-cols-[1fr_1fr_1.3fr]">
            <Field label="Quantity" id={id("quantity")} errors={errors("quantity")}>
              <Input type="number" name="quantity" id={id("quantity")} min={1} required value={fields.quantity}
                className="font-mono tabular-nums" onChange={(e) => set("quantity")(e.target.value)} />
            </Field>
            <Field label="Price" id={id("price")} errors={errors("price")}>
              <Input type="number" name="price" id={id("price")} step="0.01" min={0} value={fields.price}
                className="font-mono tabular-nums" onChange={(e) => set("price")(e.target.value)} />
            </Field>
            <div className="col-span-2 min-[480px]:col-span-1">
              <Field label="Status" id={id("status")} errors={errors("status")}>
                <ChoiceSelect name="status" id={id("status")} value={fields.status} options={statuses} onChange={set("status")} />
              </Field>
            </div>
          </div>
          {unpricedOk && <p className={cn(HINT, "m-0")}>Leave empty: priced at the next sync from the market.</p>}
          {hint && <p className={cn(HINT, "m-0")}>{hint}</p>}
          <div className="flex items-center">
            {listing ? (
              <Button type="button" variant="danger" onClick={() => setDraft({ fields, removing: true })}>Remove listing</Button>
            ) : (
              <Button type="button" variant="ghost" onClick={() => setDraft(undefined)}>Don’t list</Button>
            )}
          </div>
        </>
      )}
    </section>
  );
}
