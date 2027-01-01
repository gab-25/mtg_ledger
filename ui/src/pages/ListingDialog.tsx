import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { fieldErrors } from "../actions";
import { ApiError } from "../api/client";
import { getChoices, getItem, type Item } from "../api/collection";
import {
  deleteListing, getListing, saveListing, type Listing, type ListingFields, type ListingMarketPrice, type MarketIssue,
} from "../api/sale";
import Field, { ChoiceSelect, Errors } from "../components/Field";
import MarketPrices, { type MarketReading } from "../components/MarketPrices";
import StatusPill, { type Tone } from "../components/StatusPill";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { BUTTON_GROUP, EMPTY, HINT } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { useNotify } from "../notifications";
import { useDialogParam } from "../hooks/useDialogParam";
import MarketProduct from "./MarketProduct";

/** `?sell=<pk>`: the listing of a collection item (one per item), created or changed in a dialog (was /sale/<pk>/). */
export default function ListingDialog() {
  const { pk, close } = useDialogParam("sell");
  return (
    <Dialog open={pk !== null} onOpenChange={(open) => !open && close()}>
      {pk !== null && <ListingContent key={pk} itemPk={pk} close={close} />}
    </Dialog>
  );
}

/** The item's listing; null when it is not for sale (the API answers 404). */
async function listingOf(itemPk: number): Promise<Listing | null> {
  try {
    return await getListing(itemPk);
  } catch (e) {
    if (e instanceof ApiError && e.status === 404) return null;
    throw e;
  }
}

function ListingContent({ itemPk, close }: { itemPk: number; close: () => void }) {
  const itemQuery = useQuery({ queryKey: ["item", itemPk], queryFn: () => getItem(itemPk) });
  const listingQuery = useQuery({ queryKey: ["listing", itemPk], queryFn: () => listingOf(itemPk) });
  const choices = useQuery({ queryKey: ["choices"], queryFn: getChoices });
  const error = itemQuery.error ?? listingQuery.error ?? choices.error;
  const item = itemQuery.data;
  return (
    <DialogContent
      title={item?.name ?? "Listing"}
      description={item && <span className="font-mono text-xs">{item.set_code} · {item.condition} · {item.language}{item.foil && " · FOIL"} · {item.quantity} owned</span>}
    >
      {error ? (
        <LoadError message={error.message} close={close} />
      ) : !listingQuery.isFetchedAfterMount || listingQuery.data === undefined || !item || !choices.data ? (
        // A cached copy may predate a save or a price match: the form starts from this visit's fetch only.
        <p className={cn(EMPTY, "py-6")}>Loading…</p>
      ) : (
        <ListingForm item={item} listing={listingQuery.data} statuses={choices.data.listing_statuses} close={close} />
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

/** A listing's market price as a MarketPrices reading: none when never read (a dash). */
export function readingOf(l: ListingMarketPrice): MarketReading | null {
  if (l.market_price_at === null) return null;
  return { price: l.market_price, offers: l.market_offers, at: l.market_price_at };
}

/** Why the app found no product or price on CardTrader at the last sync, with the closest products it saw:
 * what to compare with the card, to set the price by hand. */
function IssueNote({ issue }: { issue: MarketIssue }) {
  return (
    <div role="alert" data-variant="warn" className="m-0 flex flex-col gap-1.5 rounded-md bg-warn-bg px-3 py-2 text-[13px] text-warn">
      <p className="m-0">Not found on CardTrader: {issue.text}</p>
      {issue.candidates.length > 0 && (
        <>
          <p className="m-0 text-muted-foreground">Closest on CardTrader:</p>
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

/** When the listing reaches CardTrader, by its saved state (not the status being chosen). */
function note(listing: Listing | null) {
  if (!listing) return "The listing is queued as “To publish”: it goes to CardTrader at the next sync.";
  if (listing.status === "to_publish") return "Not on CardTrader yet: it goes there at the next sync.";
  if (listing.status === "published") return "Changes to a published listing are queued as “To publish” until the next sync with CardTrader.";
  return null;
}

/** The saved listing status as a pill (the tones of the Listings page). */
const STATUS_TONES: Record<string, Tone> = { published: "ok", to_publish: "warn", paused: "off", error: "bad", sold: "off" };

/** An unsaved change: the listing's fields being edited (or a new listing's, `adding`), or the listing to remove.
 * Nothing reaches the server before Save. */
type Draft = { fields: ListingFields; adding?: boolean; removing?: boolean };

/** The fields the form starts from: the listing's, else a new listing's: the copies owned, no price (the next
 * sync prices it from the market). */
function startFields(item: Item, listing: Listing | null): ListingFields {
  if (listing) return { quantity: String(listing.quantity), price: listing.price ?? "", status: listing.status };
  return { quantity: String(item.quantity), price: "", status: "to_publish" };
}

const sameFields = (a: ListingFields, b: ListingFields) => a.quantity === b.quantity && a.price === b.price && a.status === b.status;

/** What Save does: save the listing, remove it, or nothing. */
function changeOf(item: Item, listing: Listing | null, draft: Draft | undefined): "save" | "remove" | null {
  if (!draft) return null;
  if (draft.removing) return listing ? "remove" : null;
  if (draft.adding) return "save";
  return listing && !sameFields(draft.fields, startFields(item, listing)) ? "save" : null;
}

type FormProps = { item: Item; listing: Listing | null; statuses: [string, string][]; close: () => void };

/**
 * ledger/listing_form.html: the item's listing, or a button to list it. Save applies the change (a saved listing or
 * a removal); the dialog closes when it succeeds, else stays open with the failure in the form.
 */
function ListingForm({ item, listing, statuses, close }: FormProps) {
  const notify = useNotify();
  const queryClient = useQueryClient();
  const [draft, setDraft] = useState<Draft | undefined>();
  const [error, setError] = useState<Error | null>(null);
  const [pending, setPending] = useState(false);
  const change = changeOf(item, listing, draft);

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (!change) return;
    setPending(true);
    try {
      const done = change === "remove" ? await deleteListing(item.id) : await saveListing(item.id, draft!.fields);
      setError(null);
      notify(done.messages, { afterNavigation: true });
      close();
    } catch (err) {
      setError(err instanceof Error ? err : new Error(String(err)));
    }
    // Every query reloads (lists, sidebar counters); the dialog's own listing too when it stays open.
    await queryClient.invalidateQueries();
    setPending(false);
  }

  const fields = draft?.fields ?? startFields(item, listing);
  const errors = (field: string) => fieldErrors(error, field);
  const set = (field: keyof ListingFields) => (value: string) => setDraft({ ...draft, fields: { ...fields, [field]: value } });
  const id = (field: string) => `sell_${field}`;

  const current = listing ? statuses.find(([value]) => value === listing.status)?.[1] ?? listing.status : undefined;
  const removing = listing !== null && draft?.removing === true;
  const open = (listing !== null || draft?.adding === true) && !removing;
  const hint = note(listing);
  // Only a listing not on CardTrader yet may wait without a price (the server refuses it otherwise).
  const unpricedOk = !listing?.market_listing_id;
  return (
    <form method="post" className="flex flex-col gap-4" onSubmit={submit}>
      <section aria-label="Listing" data-removing={removing || undefined}
        className={cn("flex flex-col gap-4 rounded-lg border border-line bg-surface-2 p-4", removing && "border-dashed")}>
        <div className="flex items-center justify-between gap-3">
          {current ? (
            <StatusPill tone={STATUS_TONES[listing!.status] ?? "off"}>{current}</StatusPill>
          ) : !open ? (
            <Button type="button" variant="raised" size="sm" onClick={() => setDraft({ fields, adding: true })}>List for sale</Button>
          ) : null}
        </div>
        {!listing && !open && <p className={cn(HINT, "m-0")}>Not for sale.</p>}
        {listing && (
          <div role="group" aria-labelledby={id("market")} className="flex flex-wrap items-start gap-x-4 gap-y-1 text-[13px]">
            <span id={id("market")} className="font-medium text-muted-foreground">Market price</span>
            <MarketPrices reading={readingOf(listing)} />
          </div>
        )}
        {listing?.market_issue && <IssueNote issue={listing.market_issue} />}
        {listing && <MarketProduct link={listing.market_link} />}
        {listing?.status === "error" && listing.error_message && !listing.market_issue && (
          <p role="alert" data-variant="error" className="m-0 rounded-md bg-danger-bg px-3 py-2 text-[13px] text-danger-hi">
            Rejected by CardTrader: {listing.error_message}
          </p>
        )}
        <Errors errors={failureOf(error) ?? errors("non_field_errors")} />
        {removing && (
          <div className="flex flex-wrap items-center justify-between gap-3">
            <p className="m-0 text-[13px] text-danger-hi">Removed from CardTrader when you save.</p>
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
      <div className="flex justify-end gap-3 border-t border-line pt-4">
        <Button type="button" variant="ghost" onClick={close}>Cancel</Button>
        <Button type="submit" variant="primary" disabled={pending || change === null} className="font-semibold">
          {change === "remove" ? "Save and remove listing" : "Save"}
        </Button>
      </div>
    </form>
  );
}
