import { useQuery } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { fieldErrors, useAction } from "../actions";
import { createPurchase, getNextCode, uploadAttachment, type PaidBy, type PurchaseType } from "../api/purchases";
import type { Msg } from "../api/types";
import Field, { ChoiceSelect, Errors } from "../components/Field";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { TIME_ZONE } from "../format";
import { useDialogParam } from "../hooks/useDialogParam";
import { DIALOG_FOOT } from "./RepriceDialog";

const TYPES: [PurchaseType, string][] = [
  ["collection", "Collection"], ["buylist", "Buylist"], ["restock", "Restock"], ["trade_in", "Trade-in"],
];
export const PAID_BY_LABEL: Record<PaidBy, string> = {
  cash: "Cash", bank_transfer: "Bank transfer", paypal: "PayPal", card: "Card", store_credit: "Store credit", other: "Other",
};
const PAID_BY_OPTIONS = Object.entries(PAID_BY_LABEL) as [PaidBy, string][];

/** Today in Europe/Rome as YYYY-MM-DD. */
const today = () => new Intl.DateTimeFormat("en-CA", { timeZone: TIME_ZONE }).format(new Date());

type Form = {
  type: PurchaseType; seller: string; where: string; cards_estimate: string; price_paid: string; paid_by: PaidBy;
  bought_on: string; next_step: string; notes: string;
};

/**
 * ModalNewPurchase (`?purchase=new` over Purchases): a lot bought, with what was paid. The receipt or photos chosen
 * are uploaded once the lot exists; cards get the lot when they are added or scanned.
 */
export default function PurchaseDialog() {
  const dialog = useDialogParam("purchase");
  const open = dialog.pk === "new";
  return (
    <Dialog open={open} onOpenChange={(o) => !o && dialog.close()}>
      {open && (
        <DialogContent title="New purchase" className="w-[min(640px,calc(100vw-48px))]">
          <PurchaseForm close={dialog.close} />
        </DialogContent>
      )}
    </Dialog>
  );
}

function PurchaseForm({ close }: { close: () => void }) {
  const [form, setForm] = useState<Form>(() => ({
    type: "collection", seller: "", where: "", cards_estimate: "", price_paid: "", paid_by: "bank_transfer",
    bought_on: today(), next_step: "", notes: "",
  }));
  const [files, setFiles] = useState<File[]>([]);
  const set = <K extends keyof Form>(key: K, value: Form[K]) => setForm((f) => ({ ...f, [key]: value }));
  const next = useQuery({ queryKey: ["purchases", "next-code"], queryFn: getNextCode });

  const create = useAction(
    async (f: Form) => {
      const result = await createPurchase({
        type: f.type, seller: f.seller.trim(), where: f.where.trim(),
        cards_estimate: f.cards_estimate.trim() ? Number(f.cards_estimate) : null,
        price_paid: f.price_paid.trim().replace(",", "."), paid_by: f.paid_by, bought_on: f.bought_on,
        next_step: f.next_step.trim(), notes: f.notes.trim(),
      });
      // The lot exists now: a file that fails is said, it doesn't undo the lot.
      const messages: Msg[] = [...result.messages];
      for (const file of files) {
        try {
          await uploadAttachment(result.id, file);
        } catch (err) {
          messages.push({ level: "warning", text: `${file.name} was not uploaded: ${(err as Error).message}` });
        }
      }
      return { ...result, messages };
    },
    { navigates: true },
  );
  const errors = (name: string) => fieldErrors(create.error, name);

  function submit(e: FormEvent) {
    e.preventDefault();
    create.mutate(form, { onSuccess: close });
  }

  return (
    <form className="flex flex-col gap-4" onSubmit={submit} aria-label="New purchase">
      <Errors errors={errors("non_field_errors")} />
      <div role="radiogroup" aria-label="Purchase type" className="grid grid-cols-2 gap-[3px] rounded-lg bg-muted p-[3px] min-[560px]:grid-cols-4">
        {TYPES.map(([value, label]) => (
          <button key={value} type="button" role="radio" aria-checked={form.type === value} onClick={() => set("type", value)}
            className="h-[34px] cursor-pointer rounded-md border-0 bg-transparent font-sans text-[13px] text-text-3 aria-checked:bg-card aria-checked:font-semibold aria-checked:text-foreground aria-checked:shadow-sm">
            {label}
          </button>
        ))}
      </div>
      <Errors errors={errors("type")} />

      <div className="grid grid-cols-1 gap-3 min-[560px]:grid-cols-2">
        <Field label="Seller" id="purchase-seller" errors={errors("seller")}>
          <Input id="purchase-seller" value={form.seller} onChange={(e) => set("seller", e.target.value)} />
        </Field>
        <Field label="Where" id="purchase-where" errors={errors("where")}>
          <Input id="purchase-where" value={form.where} onChange={(e) => set("where", e.target.value)} placeholder="In store, by post, at an event…" />
        </Field>
      </div>

      <div className="grid grid-cols-1 gap-3 min-[560px]:grid-cols-3">
        <Field label="Cards (approx.)" id="purchase-cards" errors={errors("cards_estimate")}>
          <Input id="purchase-cards" type="number" min="0" step="1" inputMode="numeric" className="font-mono"
            value={form.cards_estimate} onChange={(e) => set("cards_estimate", e.target.value)} />
        </Field>
        <Field label="Price paid (€)" id="purchase-price" errors={errors("price_paid")}>
          <Input id="purchase-price" required inputMode="decimal" className="font-mono" placeholder="0.00"
            value={form.price_paid} onChange={(e) => set("price_paid", e.target.value)} />
        </Field>
        <Field label="Paid by" id="purchase-paid-by" errors={errors("paid_by")}>
          <ChoiceSelect id="purchase-paid-by" value={form.paid_by} options={PAID_BY_OPTIONS}
            onChange={(v) => set("paid_by", v as PaidBy)} />
        </Field>
      </div>

      <div className="grid grid-cols-1 gap-3 min-[560px]:grid-cols-2">
        <Field label="Date" id="purchase-date" errors={errors("bought_on")}>
          <Input id="purchase-date" type="date" required value={form.bought_on} onChange={(e) => set("bought_on", e.target.value)} />
        </Field>
        <Field label="Next step" id="purchase-next" errors={errors("next_step")}>
          <Input id="purchase-next" value={form.next_step} onChange={(e) => set("next_step", e.target.value)} placeholder="Sort and grade" />
        </Field>
      </div>

      <Field label="Notes" id="purchase-notes" errors={errors("notes")}>
        <textarea id="purchase-notes" rows={3} value={form.notes} onChange={(e) => set("notes", e.target.value)}
          className="rounded-md border border-line-2 bg-background px-3 py-2 font-sans text-sm text-foreground focus-visible:outline-2 focus-visible:outline-ring" />
      </Field>

      <div className="flex flex-wrap items-center gap-3 rounded-lg border border-dashed border-line-2 px-3.5 py-3">
        <span className="flex-1 text-[13px]">
          Receipt or photos <span className="text-muted-foreground">· optional, PDF or images</span>
          {files.length > 0 && <span className="mt-1 block text-xs text-muted-foreground">{files.map((f) => f.name).join(", ")}</span>}
        </span>
        <label className="inline-flex min-h-[34px] cursor-pointer items-center rounded-md border border-line-2 bg-card px-4 text-[13.5px] font-medium hover:bg-accent">
          Upload
          <input type="file" multiple accept="application/pdf,image/*" className="sr-only" aria-label="Receipt or photos"
            onChange={(e) => setFiles(Array.from(e.target.files ?? []))} />
        </label>
      </div>

      <div className={DIALOG_FOOT}>
        <span className="flex-1 text-[12.5px] text-muted-foreground">
          {next.data ? `Creates lot ${next.data.code}. ` : ""}Cards get this lot when you add or scan them.
        </span>
        <Button type="button" onClick={close}>Cancel</Button>
        <Button type="submit" variant="primary" disabled={create.isPending}>Create lot</Button>
      </div>
    </form>
  );
}
