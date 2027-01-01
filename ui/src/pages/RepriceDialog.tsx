import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { fieldErrors, useAction } from "../actions";
import type { CollectionRow } from "../api/collection";
import { adhocReprice, type AdhocFields, type AdhocMode, type AdhocPreview } from "../api/repricing";
import type { ListingStatus, Market } from "../api/sale";
import MarketBadge, { marketName } from "../components/MarketBadge";
import Field, { ChoiceSelect, Errors } from "../components/Field";
import { useDebouncedValue } from "../hooks/useDebouncedValue";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { RadioCard, RadioGroup } from "@/components/ui/radio-group";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { NUM } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { euro, intcomma, pluralize } from "../format";
import { failureOf } from "./ListingDialog";
import { MARKETS } from "./MarketFilter";

/** The footer band of the new dialogs: grey, under a line, edge to edge (it undoes DialogContent's padding). */
export const DIALOG_FOOT =
  "mt-auto flex flex-wrap items-center gap-2 border-t border-line bg-surface-2 py-3.5 -mx-7 -mb-7 px-7 pb-3.5";

const MODES: [AdhocMode, string, string][] = [
  ["market_pct", "% of basis", "A % above or below the basis"],
  ["change", "Fixed change", "Raise or lower by € or %"],
  ["set", "Set price", "Same price for all selected"],
];
/** The value each mode starts from. */
const START: Record<AdhocMode, string> = { market_pct: "-2", change: "-5", set: "" };

type Basis = AdhocFields["basis"];
const BASES: [Basis, string][] = [["market", "Market price"], ["current", "Current price"], ["cost", "Cost"]];
type Target = "both" | Market;
const TARGETS: [Target, string][] = [["both", "Both markets"], ["cm", "Cardmarket"], ["ct", "CardTrader"]];
const UNITS: [NonNullable<AdhocFields["unit"]>, string][] = [["pct", "%"], ["eur", "€"]];

/** Wait after the last change before asking the server for a new preview. */
const PREVIEW_DEBOUNCE_MS = 300;

/** The listing of a row on a market, if active (a sold one is not on sale any more). */
export const listingOn = (r: Pick<RepriceRow, "listings">, market: Market) =>
  r.listings.find((l) => l.market === market && l.status !== "sold");

/** What the dialog reads of a selected item: the Inventory's rows, or the Listings' grouped by item (`repriceRows`). */
export type RepriceRow = Pick<CollectionRow, "id" | "quantity" | "listing_price"> & {
  listings: { market: Market; status: ListingStatus; price: string | null }[];
};

type Props = {
  /** The selected items. */
  rows: RepriceRow[];
  open: boolean;
  close: () => void;
  /** After a successful apply (the selection is cleared). */
  onDone: () => void;
};

/** ModalReprice: new prices for the selected items (vs a reference, by a fixed change, or one price), previewed by a
 * server dry run that applies the floors and "hold below cost" like the real run. */
export default function RepriceDialog({ rows, open, close, onDone }: Props) {
  const n = rows.length;
  return (
    <Dialog open={open} onOpenChange={(o) => !o && close()}>
      {open && (
        <DialogContent title={`Reprice ${n} ${pluralize(n, "listing", "listings")}`}
          className="w-[min(760px,calc(100vw-48px))]">
          <RepriceForm rows={rows} close={close} onDone={onDone} />
        </DialogContent>
      )}
    </Dialog>
  );
}

/** Where the selection is listed: that market if only one, else both. */
function defaultTarget(rows: RepriceRow[]): Target {
  const listed = MARKETS.filter((m) => rows.some((r) => listingOn(r, m)));
  return listed.length === 1 ? listed[0] : "both";
}

type Params = Omit<AdhocFields, "dry_run">;

/** Whether a preview line moves a price on one of the markets. */
const moves = (r: AdhocPreview["results"][number], markets: Market[]) =>
  markets.some((m) => r.new[m] !== null && r.new[m] !== r.now[m]);

function RepriceForm({ rows, close, onDone }: Omit<Props, "open">) {
  const [mode, setMode] = useState<AdhocMode>("market_pct");
  const [value, setValue] = useState(START.market_pct);
  const [unit, setUnit] = useState<"pct" | "eur">("pct");
  const [basis, setBasis] = useState<Basis>("market");
  const [target, setTarget] = useState<Target>(() => defaultTarget(rows));
  const markets: Market[] = target === "both" ? MARKETS : [target];

  const params: Params = {
    ids: rows.map((r) => r.id), mode, value: value.trim(), ...(mode === "change" && { unit }), basis, markets,
  };
  const key = JSON.stringify(params);
  const settled = useDebouncedValue(key, PREVIEW_DEBOUNCE_MS);
  const shown: Params = JSON.parse(settled);
  const valid = shown.value !== "" && Number.isFinite(Number(shown.value));
  const preview = useQuery({
    queryKey: ["repricing", "adhoc", settled],
    queryFn: () => adhocReprice({ ...shown, dry_run: true }),
    enabled: valid,
    placeholderData: keepPreviousData,
  });
  const run = useAction(() => adhocReprice({ ...shown, dry_run: false }), { navigates: true });

  const copies = rows.reduce((sum, r) => sum + r.quantity, 0);
  const priced = rows.filter((r) => r.listing_price !== null);
  const atPrice = priced.reduce((sum, r) => sum + Number(r.listing_price) * r.quantity, 0);
  const lines = preview.data?.results ?? [];
  const current = settled === key && !preview.isPlaceholderData && !preview.isFetching;
  const changed = current ? lines.filter((r) => moves(r, shown.markets)).length : 0;

  function chooseMode(next: AdhocMode) {
    setMode(next);
    setValue(START[next]);
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    run.mutate(undefined, { onSuccess: () => { close(); onDone(); } });
  }

  const valueLabel = mode === "set" ? "Price (€)" : mode === "market_pct" ? "Change vs basis (%)" : "Change";
  return (
    <form className="flex flex-col gap-4" onSubmit={submit}>
      <p className="m-0 -mt-2 text-[13.5px]">
        {rows.length} selected · {intcomma(copies)} {pluralize(copies, "copy", "copies")}
        {priced.length > 0 && <> · {euro(atPrice.toFixed(2), 2)} at your price</>}
      </p>
      <Errors errors={failureOf(run.error) ?? fieldErrors(run.error, "ids") ?? fieldErrors(run.error, "mode")} />

      <RadioGroup aria-label="Mode" value={mode} onValueChange={(v) => chooseMode(v as AdhocMode)}
        className="grid-cols-1 gap-2 min-[560px]:grid-cols-3">
        {MODES.map(([v, label, sub]) => (
          <RadioCard key={v} value={v} className="items-start p-3">
            <span className="flex flex-col gap-1">
              <span className="text-sm font-semibold">{label}</span>
              <span className="text-[12.5px] text-muted-foreground">{sub}</span>
            </span>
          </RadioCard>
        ))}
      </RadioGroup>

      <div className="grid grid-cols-1 gap-3 min-[560px]:grid-cols-3">
        <Field label={valueLabel} id="reprice-value" errors={fieldErrors(run.error, "value") ?? fieldErrors(run.error, "unit")}>
          <div className="flex gap-2">
            <Input id="reprice-value" type="number" step={mode === "set" ? "0.01" : "0.5"} min={mode === "set" ? 0 : undefined}
              required inputMode="decimal" className="min-w-0 flex-1 font-mono" value={value}
              onChange={(e) => setValue(e.target.value)} />
            {mode === "change" && (
              <ChoiceSelect aria-label="Unit" value={unit} options={UNITS} className="w-20"
                onChange={(v) => setUnit(v as "pct" | "eur")} />
            )}
          </div>
        </Field>
        {mode !== "set" && (
          <Field label="Based on" id="reprice-basis" errors={fieldErrors(run.error, "basis")}>
            <ChoiceSelect id="reprice-basis" value={basis} options={BASES} onChange={(v) => setBasis(v as Basis)} />
          </Field>
        )}
        <Field label="Apply to" id="reprice-markets" errors={fieldErrors(run.error, "markets")}>
          <ChoiceSelect id="reprice-markets" value={target} options={TARGETS} onChange={(v) => setTarget(v as Target)} />
        </Field>
      </div>

      <div className="overflow-hidden rounded-lg border border-line">
        <Table framed={false} aria-label="New prices" aria-busy={valid && !current} className="text-[13px]">
          <TableHeader>
            <TableRow>
              <TableHead scope="col">Card</TableHead>
              <TableHead scope="col" className="text-right">Now</TableHead>
              {shown.markets.map((m) => (
                <TableHead key={m} scope="col" className="text-right">
                  <span className="inline-flex items-center gap-1.5"><MarketBadge market={m} />{marketName(m)}</span>
                </TableHead>
              ))}
              <TableHead scope="col"><span className="sr-only">Note</span></TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {!valid || (!preview.data && !preview.isError) ? (
              <TableRow>
                <TableCell colSpan={shown.markets.length + 3} className="text-muted-foreground">
                  {valid ? "Computing the new prices…" : "Enter a value to see the new prices."}
                </TableCell>
              </TableRow>
            ) : preview.isError && !preview.data ? (
              <TableRow>
                <TableCell colSpan={shown.markets.length + 3} className="text-danger">
                  {fieldErrors(preview.error, "value")?.join(" ") ?? preview.error.message}
                </TableCell>
              </TableRow>
            ) : (
              lines.map((r) => <PreviewLine key={r.item_id} line={r} markets={shown.markets} />)
            )}
          </TableBody>
        </Table>
      </div>

      <div className={DIALOG_FOOT}>
        <span className="flex-1 text-[12.5px] text-muted-foreground">Prices go live at the next sync of each market.</span>
        <Button type="button" onClick={close}>Cancel</Button>
        <Button type="submit" variant="primary" disabled={run.isPending || changed === 0}>Apply new prices</Button>
      </div>
    </form>
  );
}

/** "€a" (or "€a / €b" when the markets differ), "—" when not listed. */
function nowText(now: AdhocPreview["results"][number]["now"], markets: Market[]) {
  const prices = [...new Set(markets.map((m) => now[m]).filter((p): p is string => p !== null))];
  return prices.length ? prices.map((p) => euro(p, 2)).join(" / ") : "—";
}

function PreviewLine({ line: r, markets }: { line: AdhocPreview["results"][number]; markets: Market[] }) {
  return (
    <TableRow>
      <TableCell>{r.name}</TableCell>
      <TableCell className={cn(NUM, "text-muted-foreground", moves(r, markets) && "line-through")}>{nowText(r.now, markets)}</TableCell>
      {markets.map((m) => (
        <TableCell key={m} className={cn(NUM, "font-medium")}>{r.new[m] === null ? "—" : euro(r.new[m], 2)}</TableCell>
      ))}
      <TableCell className="text-xs text-warn">{r.note}</TableCell>
    </TableRow>
  );
}

/** A checkbox per market (Cardmarket, CardTrader), for the bulk list and reprice. */
export function MarketChecks({ value, onChange, legend = "Markets" }: {
  value: Market[]; onChange: (markets: Market[]) => void; legend?: string;
}) {
  return (
    <fieldset className="m-0 flex flex-wrap gap-2 border-0 p-0">
      <legend className="mb-1.5 p-0 text-sm font-medium">{legend}</legend>
      {MARKETS.map((m) => {
        const id = `market-${m}`;
        const on = value.includes(m);
        return (
          <label key={m} htmlFor={id}
            className={cn("flex min-h-10 cursor-pointer items-center gap-2 rounded-md border border-line-2 bg-card px-3 text-[13px]", on && "border-primary bg-brand-bg")}>
            <Checkbox id={id} aria-label={marketName(m)} checked={on}
              onCheckedChange={(c) => onChange(MARKETS.filter((x) => (x === m ? c === true : value.includes(x))))} />
            <MarketBadge market={m} />
            <span aria-hidden="true">{marketName(m)}</span>
          </label>
        );
      })}
    </fieldset>
  );
}
