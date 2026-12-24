import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

export type Tone = "ok" | "info" | "warn" | "bad" | "off";

const TONES: Record<Tone, string> = {
  ok: "bg-ok-bg text-ok",
  info: "bg-brand-bg text-brand-hi",
  warn: "bg-warn-bg text-warn",
  bad: "bg-danger-bg text-danger-hi",
  off: "bg-muted text-text-3",
};

/** The mockup's small square status tag (tables, rule cards): tone exposed as data-tone. */
export default function StatusPill({ tone, children, className }: { tone: Tone; children: ReactNode; className?: string }) {
  return (
    <span data-tone={tone} className={cn("inline-flex w-fit items-center gap-1.5 rounded-sm px-[7px] py-0.5 text-[11.5px] font-semibold whitespace-nowrap", TONES[tone], className)}>
      {children}
    </span>
  );
}

/** Tabs with a count, underlined when current (Inventory views, Orders, Listings…). Items are links. */
export function tabClass(current: boolean) {
  return cn(
    "-mb-px border-b-2 px-3 py-2.5 text-[13px] no-underline",
    current ? "border-primary font-semibold text-foreground" : "border-transparent text-text-3 hover:text-foreground",
  );
}
