import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

export default function StatTile({ label, value, tone }: { label: string; value: ReactNode; tone?: "accent" | "warn" | "" }) {
  return (
    <div className="bg-card px-5 py-[18px]">
      <div className="text-[11px] font-semibold tracking-[.05em] text-muted-foreground uppercase">{label}</div>
      <div
        data-tone={tone || undefined}
        className={cn("font-mono font-medium tabular-nums mt-1.5 text-[22px]", tone === "accent" && "text-brand", tone === "warn" && "text-warn")}
      >
        {value}
      </div>
    </div>
  );
}

/** The strip of stat tiles at the top of a page: one bordered box split in cells that wrap on a narrow window. */
export function StatTiles({ label, children }: { label: string; children: ReactNode }) {
  return (
    <section
      aria-label={label}
      className="grid grid-cols-[repeat(auto-fit,minmax(190px,1fr))] gap-px overflow-hidden rounded-xl border border-line bg-line"
    >
      {children}
    </section>
  );
}
