import { useQuery } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { PlainLink } from "@/router/PlainLink";
import { useCommittedLocation } from "@/router/location";
import { fieldErrors, useAction } from "../actions";
import { deleteItem, getChoices, getItem, updateItem, type Choices, type Item, type ItemFields } from "../api/collection";
import { getLocations, type Location } from "../api/locations";
import Field, { ChoiceSelect, Errors } from "../components/Field";
import MarketPrices from "../components/MarketPrices";
import RetiredBadge from "../components/RetiredBadge";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { BUTTON_GROUP, EMPTY, FORM_GRID } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { categoryLabel } from "../format";
import { useMoveToGame } from "../game";
import { DIALOG_STATE, useDialogParam } from "../hooks/useDialogParam";
import { failureOf, LoadError } from "./ListingDialog";

const fieldsOf = (item: Item): ItemFields => ({
  condition: item.condition, language: item.language, foil: item.foil, quantity: String(item.quantity),
  cost: item.cost ?? "", location: item.location, lot: item.lot ?? "",
});

export const LOCATIONS_KEY = ["locations"];


/** "12 free slots", "full", or "" for a location without a capacity. */
export function freeText(l: Pick<Location, "free">) {
  if (l.free === null) return "";
  return l.free <= 0 ? "full" : `${l.free} free ${l.free === 1 ? "slot" : "slots"}`;
}

/** The known locations as a datalist for a location input: each code with its free slots. */
export function LocationOptions({ id, locations }: { id: string; locations: Location[] | undefined }) {
  return (
    <datalist id={id}>
      {locations?.map((l) => <option key={l.code} value={l.code} label={freeText(l) || undefined} />)}
    </datalist>
  );
}

/** What the copies are of: "2XM #107 · borderless", or "BLB · booster_box" for sealed. */
export function itemContext(item: Item) {
  return [
    item.set_code + (item.number ? ` #${item.number}` : ""), item.variant, item.kind === "sealed" ? categoryLabel(item.category) : "",
  ].filter(Boolean).join(" · ");
}

/** `?edit=<pk>`: the copies of a collection item, edited in a dialog (was /cards/<pk>/). */
export default function ItemDialog() {
  const { pk, close } = useDialogParam("edit");
  return (
    <Dialog open={pk !== null} onOpenChange={(open) => !open && close()}>
      {pk !== null && <ItemContent key={pk} pk={pk} close={close} />}
    </Dialog>
  );
}

type ContentProps = { pk: number; close: () => void };

function ItemContent({ pk, close }: ContentProps) {
  const item = useQuery({ queryKey: ["item", pk], queryFn: () => getItem(pk) });
  const choices = useQuery({ queryKey: ["choices"], queryFn: getChoices });
  useMoveToGame(item.data?.game);
  const error = item.error ?? choices.error;
  return (
    <DialogContent title={item.data?.name ?? "Card"} description={item.data && itemContext(item.data)}>
      {item.data && !item.data.in_catalog && <RetiredBadge inCatalog={false} className="self-start" />}
      {error ? (
        <LoadError message={error.message} close={close} />
      ) : !item.isFetchedAfterMount || !item.data || !choices.data ? (
        // A cached copy may predate a save: the form starts from this visit's fetch only.
        <p className={cn(EMPTY, "py-6")}>Loading…</p>
      ) : (
        <ItemForm item={item.data} choices={choices.data} close={close} />
      )}
    </DialogContent>
  );
}

type FormProps = { item: Item; choices: Choices; close: () => void };

/** ledger/item_form.html, copies only: condition and foil for cards, language, quantity, purchase cost and storage
 * location; above them, the market price read on each market its copies are listed on. */
function ItemForm({ item, choices, close }: FormProps) {
  const [fields, setFields] = useState<ItemFields>(fieldsOf(item));
  // A product's condition and foil are hidden but still sent: the server's form needs them and keeps NM/non-foil.
  const save = useAction((data: ItemFields) => updateItem(item.id, data), { navigates: true });
  const remove = useAction(() => deleteItem(item.id), { navigates: true });
  const errors = (name: string) => fieldErrors(save.error, name);
  // Optional help: without it the location is a plain text box.
  const locations = useQuery({ queryKey: LOCATIONS_KEY, queryFn: () => getLocations() });
  const known = locations.data?.results.find((l) => l.code === fields.location?.trim());

  const set = (name: keyof ItemFields) => (e: { target: HTMLInputElement }) => setValue(name, e.target.value);
  const setValue = (name: keyof ItemFields, value: string | boolean) => setFields((f) => ({ ...f, [name]: value }));

  function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    save.mutate(fields, { onSuccess: close });
  }

  // The listing of these copies: the sell dialog takes this one's place (Back still closes it).
  const opened = useCommittedLocation((l) => l.state.dialog === true);

  function confirmRemove() {
    if (window.confirm(`Remove ${item.name} from the collection?`)) remove.mutate(undefined, { onSuccess: close });
  }

  const select = (name: "condition" | "language", label: string, options: [string, string][]) => (
    <Field label={label} id={`edit_${name}`} errors={errors(name)}>
      <ChoiceSelect name={name} id={`edit_${name}`} value={fields[name]} options={options} onChange={(v) => setValue(name, v)} />
    </Field>
  );

  return (
    <form method="post" className="flex flex-col gap-5" onSubmit={submit}>
      <Errors errors={failureOf(save.error) ?? failureOf(remove.error) ?? errors("non_field_errors")} />
      {(item.has_listing || item.market.length > 0) && (
        <div role="group" aria-labelledby="edit_market" className="flex flex-wrap items-start gap-x-4 gap-y-1 text-[13px]">
          <span id="edit_market" className="font-medium text-muted-foreground">Market price</span>
          <MarketPrices readings={item.market} />
        </div>
      )}
      <div className={FORM_GRID}>
        {item.kind !== "sealed" && select("condition", "Condition", choices.conditions)}
        {select("language", "Language", choices.languages)}
        <Field label="Quantity" id="edit_quantity" errors={errors("quantity")}>
          <Input type="number" name="quantity" id="edit_quantity" min={0} required value={fields.quantity}
            onChange={set("quantity")} />
        </Field>
        <Field label="Cost" id="edit_cost" help="€ per copy, optional" errors={errors("cost")}>
          <Input type="number" name="cost" id="edit_cost" min={0} step="0.01" inputMode="decimal" className="font-mono"
            value={fields.cost} onChange={set("cost")} />
        </Field>
        <Field label="Location" id="edit_location" help={known && freeText(known) ? freeText(known) : undefined}
          errors={errors("location")}>
          <Input type="text" name="location" id="edit_location" maxLength={40} placeholder="e.g. A3·12" className="font-mono"
            list="edit_location_options" autoComplete="off" value={fields.location} onChange={set("location")} />
        </Field>
        <LocationOptions id="edit_location_options" locations={locations.data?.results} />
        <Field label="Purchase lot" id="edit_lot" help="Lot code, optional" errors={errors("lot")}>
          <Input type="text" name="lot" id="edit_lot" maxLength={20} placeholder="e.g. PL-0412" className="font-mono"
            autoComplete="off" value={fields.lot} onChange={set("lot")} />
        </Field>
        {item.kind !== "sealed" && (
          <Field label="Foil" id="edit_foil" errors={errors("foil")} check>
            <Checkbox name="foil" id="edit_foil" checked={fields.foil} onCheckedChange={(c) => setValue("foil", c === true)} />
          </Field>
        )}
      </div>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className={BUTTON_GROUP}>
          <Button type="submit" variant="primary" disabled={save.isPending}>Save</Button>
          <Button type="button" variant="ghost" onClick={close}>Cancel</Button>
          <Button asChild>
            <PlainLink from="/$game/inventory" to="." search={(prev) => ({ ...prev, edit: undefined, sell: item.id })} replace
              state={opened ? DIALOG_STATE : undefined} resetScroll={false}>
              {item.has_listing ? "Edit listing" : "Sell"}
            </PlainLink>
          </Button>
        </div>
        <Button type="button" variant="danger" disabled={remove.isPending} onClick={confirmRemove}>Remove from collection</Button>
      </div>
    </form>
  );
}
