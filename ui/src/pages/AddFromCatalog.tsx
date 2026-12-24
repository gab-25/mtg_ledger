import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useRef, useState, type FormEvent } from "react";
import { fieldErrors, useAction } from "../actions";
import type { Printing } from "../api/catalog";
import { ApiError } from "../api/client";
import { addToCollection, getChoices, type CatalogItemFields, type Choices } from "../api/collection";
import { getLocations, suggestLocation } from "../api/locations";
import { getQuote, type Quote } from "../api/repricing";
import type { Market } from "../api/sale";
import Field, { ChoiceSelect, Errors } from "../components/Field";
import { PlusIcon } from "../components/icons";
import MarketBadge, { marketName } from "../components/MarketBadge";
import { useDebouncedValue } from "../hooks/useDebouncedValue";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { cn } from "@/lib/utils";
import { euro, pluralize } from "../format";
import { MARKETS } from "./MarketFilter";
import { freeText, LOCATIONS_KEY, LocationOptions } from "./ItemDialog";
import { DIALOG_FOOT } from "./RepriceDialog";

type Props = { printing: Printing; onAdded: () => void };

/** Where a printing comes from, as the catalog shows it: "M21 #1 · borderless". */
export function printingLabel(p: Printing) {
  return [`${p.expansion_code.toUpperCase()}${p.number ? ` #${p.number}` : ""}`, p.variant]
    .filter(Boolean)
    .join(" · ");
}

/** The "Add" button of a catalog row and its "Add stock" dialog (ModalAddStock), which adds copies to the stock. */
export default function AddFromCatalog({ printing, onAdded }: Props) {
  const [open, setOpen] = useState(false);
  const added = useRef(false); // closed after a successful add: focus goes to the search, not back to the button
  return (
    <Dialog open={open} onOpenChange={setOpen}>
      <Button type="button" size="sm"
        onClick={() => { added.current = false; setOpen(true); }}>
        <PlusIcon />Add
      </Button>
      <DialogContent
        title="Add stock"
        className="w-[min(720px,calc(100vw-48px))]"
        onCloseAutoFocus={(e) => {
          if (!added.current) return;
          e.preventDefault();
          onAdded();
        }}
      >
        {open && (
          <AddForm printing={printing}
            onAdded={() => { added.current = true; }}
            onDone={() => setOpen(false)} />
        )}
      </DialogContent>
    </Dialog>
  );
}

/** The product being added: thumb, name, "Set · CODE #n · Rarity" (the catalog holds no prices). */
function PrintingCard({ printing: p }: { printing: Printing }) {
  const line = [p.expansion_name, printingLabel(p), p.rarity].filter(Boolean).join(" · ");
  return (
    <div className="flex items-center gap-2.5 rounded-md border border-primary bg-card px-2.5 py-2 shadow-[0_0_0_3px_var(--color-brand-bg)]">
      {p.image_url ? (
        <img src={p.image_url} alt="" className="h-[42px] w-[30px] flex-none rounded-[3px] object-cover" />
      ) : (
        <span aria-hidden="true" className="h-[42px] w-[30px] flex-none rounded-[3px] bg-muted" />
      )}
      <span className="flex min-w-0 flex-col">
        <span className="text-sm font-semibold">{p.name}</span>
        <span className="text-xs text-muted-foreground">{line}</span>
      </span>
    </div>
  );
}

/** `location` null: not typed yet, the suggested location (most free slots for the copies) fills it. */
const INITIAL = {
  condition: "NM", language: "EN", foil: false, quantity: "1", cost: "", location: null as string | null, lot: "",
  list_on: [] as Market[],
};

/** Wait after the last change before asking the server for a new quote. */
const QUOTE_DEBOUNCE_MS = 300;

type FormProps = { printing: Printing; onAdded: () => void; onDone: () => void };

function AddForm({ printing, onAdded, onDone }: FormProps) {
  const choices = useQuery({ queryKey: ["choices"], queryFn: getChoices });
  const card = printing.kind === "card";
  const [fields, setFields] = useState(INITIAL);
  const save = useAction(addToCollection, { navigates: true });
  const errors = (name: string) => fieldErrors(save.error, name);
  // Any other failure also goes to the page banner, hidden behind the dialog: repeat it here.
  const failure = save.error && !(save.error instanceof ApiError && save.error.fields) ? [save.error.message] : undefined;

  const set = (patch: Partial<typeof fields>) => setFields((f) => ({ ...f, ...patch }));

  // Where the copies could go: the known locations (free slots) and the one with the most room for them. Optional
  // help: a failure leaves the plain text box.
  const locations = useQuery({ queryKey: LOCATIONS_KEY, queryFn: () => getLocations() });
  const qtyForSuggestion = useDebouncedValue(Math.max(1, Math.floor(Number(fields.quantity) || 1)), QUOTE_DEBOUNCE_MS);
  const suggestion = useQuery({
    queryKey: [...LOCATIONS_KEY, "suggest", qtyForSuggestion],
    queryFn: () => suggestLocation(qtyForSuggestion),
    placeholderData: keepPreviousData,
  });
  const locationValue = fields.location ?? suggestion.data?.code ?? "";
  const chosen = locations.data?.results.find((l) => l.code === locationValue.trim());
  const free = chosen ? freeText(chosen) : "";

  // What the repricing rules would ask for these copies on each market (refetched as the form changes).
  const quoteFor = JSON.stringify({
    printing: printing.id,
    ...(card && { condition: fields.condition, foil: fields.foil }),
    language: fields.language,
    ...(fields.cost.trim() && { cost: fields.cost.trim() }),
  });
  const settledQuote = useDebouncedValue(quoteFor, QUOTE_DEBOUNCE_MS);
  const quote = useQuery({
    queryKey: ["repricing", "quote", settledQuote],
    queryFn: () => getQuote(JSON.parse(settledQuote)),
    placeholderData: keepPreviousData,
  });

  /** Adds the copies; `another` keeps the dialog open with the form restarted ("Add another"). */
  function send(another: boolean) {
    const cost = fields.cost.trim();
    const location = locationValue.trim();
    const lot = fields.lot.trim();
    const body: CatalogItemFields = {
      printing: printing.id,
      ...(card && { condition: fields.condition, foil: fields.foil }),
      language: fields.language,
      quantity: fields.quantity,
      ...(cost && { cost }),
      ...(location && { location }),
      ...(lot && { lot }),
      ...(fields.list_on.length > 0 && { list_on: fields.list_on }),
    };
    save.mutate(body, {
      onSuccess: () => {
        onAdded();
        if (another) setFields(INITIAL);
        else onDone();
      },
    });
  }

  const select = (name: "condition" | "language", label: string, options: Choices["conditions"]) => (
    <Field label={label} id={`add_${name}`} errors={errors(name)}>
      <ChoiceSelect name={name} id={`add_${name}`} value={fields[name]} options={options} onChange={(v) => set({ [name]: v })} />
    </Field>
  );

  const qty = Math.max(0, Math.floor(Number(fields.quantity) || 0));
  const cost = fields.cost.trim() === "" ? null : Number(fields.cost);
  const costTotal = cost === null ? null : cost * qty;
  const copies = `${qty || 1} ${pluralize(qty || 1, "copy", "copies")}`;
  const listed = fields.list_on.length;

  return (
    <form method="post" className="flex flex-col gap-4" onSubmit={(e: FormEvent) => { e.preventDefault(); send(false); }}>
      <div className="flex flex-col gap-1.5">
        <span className="text-sm font-medium">Card</span>
        <PrintingCard printing={printing} />
      </div>
      <Errors errors={failure ?? errors("non_field_errors") ?? errors("printing")} />
      <div className="grid grid-cols-2 gap-3 min-[560px]:grid-cols-4">
        {card && select("condition", "Condition", choices.data?.conditions ?? [])}
        {select("language", "Language", choices.data?.languages ?? [])}
        {card && (
          <Field label="Finish" id="add_finish" errors={errors("foil")}>
            <ChoiceSelect name="finish" id="add_finish" value={fields.foil ? "foil" : "normal"}
              options={[["normal", "Normal"], ["foil", "Foil"]]} onChange={(v) => set({ foil: v === "foil" })} />
          </Field>
        )}
        <Field label="Copies" id="add_quantity" errors={errors("quantity")}>
          <Input type="number" name="quantity" id="add_quantity" min={1} required className="font-mono" value={fields.quantity}
            onChange={(e) => set({ quantity: e.target.value })} />
        </Field>
      </div>
      <div className="grid grid-cols-2 gap-3 min-[560px]:grid-cols-3">
        <Field label="Cost per copy" id="add_cost" help="€, optional" errors={errors("cost")}>
          <Input type="number" name="cost" id="add_cost" min={0} step="0.01" inputMode="decimal" className="font-mono"
            value={fields.cost} onChange={(e) => set({ cost: e.target.value })} />
        </Field>
        <Field label="Location" id="add_location" errors={errors("location")}>
          <span className="relative flex">
            <Input type="text" name="location" id="add_location" maxLength={40} placeholder="e.g. A3·12"
              list="add_location_options" autoComplete="off" aria-describedby={free ? "add_location_free" : undefined}
              className={cn("font-mono", free && "pr-28")}
              value={locationValue} onChange={(e) => set({ location: e.target.value })} />
            {free && (
              <span id="add_location_free" data-tone={(chosen?.free ?? 1) <= 0 ? "warn" : undefined}
                className="pointer-events-none absolute inset-y-0 right-2.5 flex items-center text-xs whitespace-nowrap text-muted-foreground data-[tone=warn]:text-warn">
                · {free}
              </span>
            )}
          </span>
          <LocationOptions id="add_location_options" locations={locations.data?.results} />
        </Field>
        <Field label="Purchase lot" id="add_lot" help="Lot code, optional" errors={errors("lot")}>
          <Input type="text" name="lot" id="add_lot" maxLength={20} placeholder="e.g. PL-0415" className="font-mono"
            autoComplete="off" value={fields.lot} onChange={(e) => set({ lot: e.target.value })} />
        </Field>
      </div>

      <ListOn value={fields.list_on} onChange={(list_on) => set({ list_on })} quote={quote.data}
        failed={quote.isError} errors={errors("list_on")} />

      {/* No stock value: the catalog holds no prices. */}
      {costTotal !== null && (
        <p role="status" aria-label="Summary" className="m-0 flex flex-wrap gap-4 rounded-lg bg-muted px-3.5 py-3 text-[13px]">
          <span>Cost <b className="font-mono">{euro(costTotal.toFixed(2), 2)}</b></span>
        </p>
      )}

      <div className={DIALOG_FOOT}>
        <span className="flex-1 text-[12.5px] text-muted-foreground">
          {listed
            ? `Saved to stock and listed on ${listed} ${pluralize(listed, "market", "markets")} at the next sync.`
            : "Copies matching a stack you have join it."}
        </span>
        <Button type="button" disabled={save.isPending}
          onClick={(e) => { if (e.currentTarget.form?.reportValidity()) send(true); }}>Add another</Button>
        <Button type="submit" variant="primary" disabled={save.isPending}>Add {copies}</Button>
      </div>
    </form>
  );
}

/**
 * "Price €1.20 · Bulk": the quoted price and the rule that sets it (floor and note after). Without a price (no rule
 * sets one) the listing is priced at the next sync from its market; the server's note says the same, so it is left out.
 */
function quoteText(q: Quote["markets"][number] | undefined, failed: boolean) {
  if (!q) return failed ? "Price not available" : "Price …";
  if (q.price === null) return "No rule sets a price: priced at the next sync";
  return [`Price ${euro(q.price, 2)}`, q.rule, q.floor_rule && `floor: ${q.floor_rule}`, q.note]
    .filter(Boolean).join(" · ");
}

/** "List for sale": a checkbox per market with the price the rules would set there. */
function ListOn({ value, onChange, quote, failed, errors }: {
  value: Market[]; onChange: (markets: Market[]) => void; quote: Quote | undefined; failed: boolean; errors?: string[];
}) {
  return (
    <fieldset className="m-0 flex flex-col gap-2 border-0 p-0">
      <legend className="mb-1.5 p-0 text-sm font-medium">List for sale</legend>
      <div className="grid grid-cols-1 gap-3 min-[560px]:grid-cols-2">
        {MARKETS.map((m) => {
          const id = `add_list_${m}`;
          const on = value.includes(m);
          return (
            <label key={m} htmlFor={id}
              className={cn("flex cursor-pointer items-start gap-2.5 rounded-lg border border-line px-3 py-2.5", on && "border-primary bg-brand-bg")}>
              <Checkbox id={id} aria-label={`List on ${marketName(m)}`} checked={on} className="mt-0.5"
                onCheckedChange={(c) => onChange(MARKETS.filter((x) => (x === m ? c === true : value.includes(x))))} />
              <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className="flex items-center gap-1.5 text-sm font-medium"><MarketBadge market={m} />{marketName(m)}</span>
                <span className="text-[12.5px] text-muted-foreground">
                  {quoteText(quote?.markets.find((q) => q.market === m), failed)}
                </span>
              </span>
            </label>
          );
        })}
      </div>
      <Errors errors={errors} />
    </fieldset>
  );
}
