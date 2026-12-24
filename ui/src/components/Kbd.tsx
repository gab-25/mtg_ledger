import type { ReactNode } from "react";
import { cn } from "@/lib/utils";

/** A keyboard shortcut shown next to its action. Hidden from screen readers (aria-keyshortcuts names it), so a button
 *  keeps its plain accessible name. */
export default function Kbd({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <kbd
      aria-hidden="true"
      className={cn(
        "inline-flex min-w-5 items-center justify-center rounded-sm border border-line-2 px-1 font-mono text-[11px] leading-[18px] font-normal text-muted-foreground",
        className,
      )}
    >
      {children}
    </kbd>
  );
}
