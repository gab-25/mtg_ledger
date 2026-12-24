import { Button } from "@/components/ui/button";
import { SUB } from "@/lib/styles";
import { cn } from "@/lib/utils";
import type { Line } from "../api/types";
import Kbd from "./Kbd";

export type Toast = { state: string; line: Line | null; error?: boolean; helpUrl?: string; retry?: boolean };

const BOX = "flex gap-3.5 rounded-xl border border-ok-line bg-ok-bg p-3.5";

export function lineMeta(line: Line) {
  const p = line.printing;
  const where = p ? `${p.expansion.code.toUpperCase()} ${p.number}`.trim() : "";
  return [where, p?.variant, line.condition, line.language, line.foil ? "Foil" : ""].filter(Boolean).join(" · ");
}

/** The camera's "last card" box: what happened to the last photo, with Foil (F) and Undo (Backspace) for the card. */
type Props = { toast: Toast | null; onFoil: () => void; onUndo: () => void; onRetry: () => void };

export default function LastCardToast({ toast, onFoil, onUndo, onRetry }: Props) {
  if (!toast) return <div className={BOX} role="status" aria-live="polite" hidden />;
  const { state, line, error, helpUrl, retry } = toast;
  const printing = line?.printing;
  return (
    <div data-tone={error ? "error" : "ok"} className={cn(BOX, error && "border-warn-line bg-warn-bg")} role="status" aria-live="polite">
      {printing?.image_url && <img className="aspect-[63/88] w-[84px] flex-none rounded-md object-cover" src={printing.image_url} alt="" />}
      <div className="flex min-w-0 flex-1 flex-col gap-1">
        <span className={cn("text-xs font-semibold", error ? "text-warn" : "text-ok")}>{state}</span>
        {helpUrl && <a className="text-[13px] text-brand-hi" href={helpUrl}>See how to fix it</a>}
        {printing && (
          <>
            <span className="truncate text-[17px] font-semibold">{printing.name}</span>
            <span className={cn(SUB, "font-mono")}>{lineMeta(line)}</span>
          </>
        )}
        {(retry || printing) && (
          <div className="mt-auto flex flex-wrap gap-2 pt-1.5">
            {retry && <Button type="button" size="sm" onClick={onRetry}>Retry</Button>}
            {printing && (
              <>
                <Button type="button" size="sm" className="aria-pressed:border-primary aria-pressed:text-brand-hi" aria-pressed={line.foil}
                  aria-keyshortcuts="F" onClick={onFoil}>
                  Foil <Kbd>F</Kbd>
                </Button>
                <Button type="button" size="sm" variant="ghost" aria-keyshortcuts="Backspace" onClick={onUndo}>
                  Undo <Kbd>⌫</Kbd>
                </Button>
              </>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
