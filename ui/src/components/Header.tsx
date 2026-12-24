import type { ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { META } from "@/lib/styles";
import { useParams } from "@tanstack/react-router";
import { PlainLink } from "@/router/PlainLink";
import { lastGame } from "../game";
import { Logo, Wordmark } from "./icons";
import { cn } from "@/lib/utils";

/** A page's title: eyebrow, h1 and the page actions on the right. */
export function PageHead({ eyebrow, title, meta, actions }: { eyebrow?: ReactNode; title: ReactNode; meta?: ReactNode; actions?: ReactNode }) {
  return (
    <header className="flex flex-wrap items-end justify-between gap-4">
      <div>
        {eyebrow && <div className="text-xs font-semibold tracking-[.06em] text-muted-foreground uppercase print:text-[#444]">{eyebrow}</div>}
        <h1 className="mt-1 mb-0 text-[26px] font-semibold tracking-[-.01em]">{title}</h1>
        {meta && <div className={cn(META, "mt-1.5")}>{meta}</div>}
      </div>
      {actions && <div className="flex flex-wrap items-center gap-3 [&_form]:m-0">{actions}</div>}
    </header>
  );
}

/** The top of every non-camera screen: app name and the way back to cardledger_core (no sidebar). */
export default function Header({ eyebrow, title, actions }: { eyebrow?: ReactNode; title: ReactNode; actions?: ReactNode }) {
  const game = useParams({ strict: false }).game ?? lastGame();
  return (
    <>
      <nav className="flex items-center justify-between gap-3" aria-label="Main navigation">
        <PlainLink className="flex items-center gap-3 text-foreground no-underline hover:text-foreground" to="/$game" params={{ game }}>
          <Logo />
          <Wordmark className="text-xl" />
        </PlainLink>
        <Button asChild variant="ghost" size="sm">
          <PlainLink to="/$game/inventory" params={{ game }}>
            <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
              <path d="M15 18l-6-6 6-6" />
            </svg>
            Collection
          </PlainLink>
        </Button>
      </nav>
      <PageHead eyebrow={eyebrow} title={title} actions={actions} />
    </>
  );
}
