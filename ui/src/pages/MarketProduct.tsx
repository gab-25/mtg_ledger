import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { fieldErrors } from "../actions";
import { setMarketLink, type Market, type MarketLink } from "../api/sale";
import Field, { Errors } from "../components/Field";
import { marketName } from "../components/MarketBadge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { HINT } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { failureOf } from "./ListingDialog";

type Props = {
  itemPk: number;
  market: Market;
  link: MarketLink;
  /** The listing has a market issue: the field starts open. */
  openAtStart: boolean;
};

/**
 * The card's product on the market (the seller's own link), and the way to correct it: paste the product's URL
 * (Link) or clear it. Applied at once, apart from the listing's Save; the server refuses it (409) while a listing of
 * the card is still on that market.
 */
export default function MarketProduct({ itemPk, market, link, openAtStart }: Props) {
  const name = marketName(market);
  const queryClient = useQueryClient();
  const [editing, setEditing] = useState(openAtStart);
  const [url, setUrl] = useState("");
  const save = useMutation({
    mutationFn: (value: string) => setMarketLink(itemPk, market, value),
    onSuccess: async () => {
      setEditing(false);
      setUrl("");
      await queryClient.invalidateQueries();
    },
  });
  const id = `sell_${market}_product_url`;
  const labelId = `sell_${market}_product`;
  return (
    <div role="group" aria-labelledby={labelId} className="flex flex-col gap-2 text-[13px]">
      <div className="flex flex-wrap items-center gap-x-4 gap-y-1">
        <span id={labelId} className="font-medium text-muted-foreground">Market product</span>
        {link.product_id !== null ? (
          <span className="flex items-center gap-3">
            <span className="font-mono">#{link.product_id}</span>
            {link.url && <a href={link.url} target="_blank" rel="noreferrer" className="underline">Open on {name}</a>}
          </span>
        ) : link.pending_url ? (
          <span className="break-all">Waiting to be read at the next sync: {link.pending_url}</span>
        ) : (
          <span className="text-muted-foreground">Not linked yet: found at the next sync</span>
        )}
        {!editing && <Button type="button" variant="ghost" size="sm" onClick={() => setEditing(true)}>Change</Button>}
      </div>
      {editing && (
        <div className="flex flex-col gap-2">
          <Field label="Product URL" id={id} errors={fieldErrors(save.error, "url")}>
            <Input type="url" id={id} value={url} placeholder={`The card's page on ${name}`}
              onChange={(e) => setUrl(e.target.value)} />
          </Field>
          <Errors errors={failureOf(save.error) ?? fieldErrors(save.error, "non_field_errors")} />
          <p className={cn(HINT, "m-0")}>Open the card on {name} and paste the address of its page.</p>
          <div className="flex flex-wrap gap-2">
            <Button type="button" variant="raised" size="sm" disabled={save.isPending || !url.trim()} onClick={() => save.mutate(url.trim())}>Link</Button>
            {(link.product_id !== null || link.pending_url) && (
              <Button type="button" variant="ghost" size="sm" disabled={save.isPending} onClick={() => save.mutate("")}>Clear link</Button>
            )}
            <Button type="button" variant="ghost" size="sm" onClick={() => { setEditing(false); save.reset(); }}>Cancel</Button>
          </div>
        </div>
      )}
    </div>
  );
}
