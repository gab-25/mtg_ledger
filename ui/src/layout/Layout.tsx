import type { ReactNode } from "react";
import { Outlet } from "@tanstack/react-router";
import { PlainLink } from "@/router/PlainLink";
import { useCommittedLocation } from "@/router/location";
import { Archive, BarChart3, BookOpen, Boxes, LayoutDashboard, RefreshCw, ShoppingBag, ShoppingCart, Tag, TrendingUp, Truck } from "lucide-react";
import { cn } from "@/lib/utils";
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "@/components/ui/tooltip";
import type { Me, MarketStatus } from "../api/account";
import GameSelect from "../components/GameSelect";
import MarketBadge from "../components/MarketBadge";
import PageState from "../components/PageState";
import { Logo, Wordmark } from "../components/icons";
import { intcomma } from "../format";
import { splitGamePath, useShownGame } from "../game";
import { useMe } from "../hooks/useMe";
import { Messages } from "../notifications";

type Section = "overview" | "collection" | "sale" | "catalog" | "orders" | "shipments" | "repricing" | "purchases" | "reports" | "locations" | "sync" | "profile" | null;

/** Which sidebar link a page belongs to (base.html's "nav"): `/<game>/…` is read from what follows the game. */
export function section(pathname: string): Section {
  const [, rest = ""] = splitGamePath(pathname) ?? [null, pathname.replace(/^\/+/, "")];
  const first = rest.split("/")[0];
  if (first === "inventory" || first === "cards") return "collection";
  if (first === "") return "overview";
  if (first === "overview") return "overview";
  if (first === "catalog") return "catalog";
  if (first === "sale") return "sale";
  if (first === "orders") return "orders";
  if (first === "shipments") return "shipments";
  if (first === "repricing") return "repricing";
  if (first === "purchases") return "purchases";
  if (first === "reports") return "reports";
  if (first === "locations") return "locations";
  if (first === "sync") return "sync";
  if (first === "account") return "profile";
  return null;
}

/** Orders waiting to be packed (or picked); an older backend only sends orders to ship. */
export const toPack = (counts: Me["counts"]) => counts.orders_to_pack ?? counts.orders_to_ship;

/** "Gabriele Rossi" → "GR"; without a full name, the username's first letter. */
export function initials(user: Me["user"]): string {
  const words = user.full_name.trim().split(/\s+/).filter(Boolean);
  const letters = words.length ? words.slice(0, 2).map((w) => w[0]) : [user.username[0] ?? ""];
  return letters.join("").toUpperCase();
}

/** What the sidebar says of a marketplace's sync, and the colour of its dot. */
const MARKET_STATE: Record<MarketStatus["status"], { text: string; dot: string }> = {
  ok: { text: "synced", dot: "bg-ok" },
  error: { text: "sync error", dot: "bg-danger" },
  never: { text: "never synced", dot: "bg-line-hover" },
  off: { text: "not connected", dot: "bg-line-hover" },
};

/**
 * base.html: the dark sidebar (sections with counters, the user, the marketplaces' sync), messages, then the page.
 * The game is chosen once for every page in the sidebar (`GameSelect`), at the head of the pages it filters.
 */
export default function Layout({ children }: { children?: ReactNode }) {
  const { data: me, error } = useMe();
  // The page on screen's, not the one a navigation is loading.
  const nav = section(useCommittedLocation((l) => l.pathname));
  const game = useShownGame();
  if (!me) {
    return <PageState error={error} />;
  }

  return (
    <div className="flex min-h-screen bg-[linear-gradient(to_right,var(--color-sidebar)_232px,var(--color-background)_232px)] max-[1099px]:bg-[linear-gradient(to_right,var(--color-sidebar)_64px,var(--color-background)_64px)] print:block print:bg-none">
      <Sidebar me={me} game={game} nav={nav} />
      <main className="flex min-w-0 flex-1 flex-col gap-7 px-[clamp(16px,3vw,48px)] py-8 print:p-0">
        <Messages />
        {children ?? <Outlet />}
      </main>
    </div>
  );
}

type NavProps = { me: Me; game: string; nav: Section };

/** Under 1100px the sidebar is a column of icons (`max-[1099px]:`): names in tooltips, only the alert counters. */
const COMPACT = "max-[1099px]:sr-only";

/** The sidebar: dark in both themes, so its contents take the dark tokens. Under 1100px, a column of icons. */
function Sidebar({ me, game, nav }: NavProps) {
  const { user, counts, markets } = me;
  return (
    <nav
      data-theme="dark"
      aria-label="Main navigation"
      className="sticky top-0 z-40 flex h-screen w-[232px] flex-none flex-col gap-5 overflow-y-auto border-r border-side-line bg-sidebar px-3 py-[18px] text-side-fg max-[1099px]:w-16 max-[1099px]:px-2 print:hidden"
    >
      <PlainLink className="flex items-center gap-2.5 px-2 py-1 text-white no-underline hover:text-white max-[1099px]:justify-center max-[1099px]:px-0" to="/$game/overview" params={{ game }}>
        <Logo size={28} />
        <Wordmark className={cn("text-[15px]", COMPACT)} />
      </PlainLink>
      <TooltipProvider>
        {/* The game selector heads the pages it filters; the pages the same for every game (SAME_FOR_EVERY_GAME) follow, outside the box. */}
        <div role="group" aria-label="Pages of this game" className="flex flex-col gap-0.5 rounded-lg border border-side-line p-1.5 max-[1099px]:p-1">
          <GameSelect className="mb-1.5 w-full border-side-line bg-side-hover text-[13px] text-white max-[1099px]:justify-center max-[1099px]:px-1 max-[1099px]:text-[11px] max-[1099px]:[&>svg]:hidden" />
          <SideLink game={game} to="/$game/overview" active={nav === "overview"} icon={<LayoutDashboard size={18} aria-hidden="true" />} label="Overview" />
          <SideLink game={game} to="/$game/inventory" active={nav === "collection"} icon={<Boxes size={18} aria-hidden="true" />} label="Inventory">
            {counts.copies > 0 && <NavCount value={counts.copies} label="copies" variant="muted" />}
          </SideLink>
          <SideLink game={game} to="/$game/catalog" active={nav === "catalog"} icon={<BookOpen size={18} aria-hidden="true" />} label="Catalog" />
          <SideLink game={game} to="/$game/sale" active={nav === "sale"} icon={<Tag size={18} aria-hidden="true" />} label="Listings">
            {counts.live_listings > 0 && <NavCount value={counts.live_listings} label="live listings" variant="muted" />}
          </SideLink>
          <SideLink game={game} to="/$game/reports" active={nav === "reports"} icon={<BarChart3 size={18} aria-hidden="true" />} label="Reports" />
        </div>

        <div className="-mt-2 flex flex-col gap-0.5">
          <SideLink game={game} to="/$game/orders" active={nav === "orders"} icon={<ShoppingCart size={18} aria-hidden="true" />} label="Orders">
            {toPack(counts) > 0 && <NavCount value={toPack(counts)} label="orders to pack" variant="gold" />}
          </SideLink>
          <SideLink game={game} to="/$game/shipments" active={nav === "shipments"} icon={<Truck size={18} aria-hidden="true" />} label="Shipments">
            {counts.shipment_problems > 0 && <NavCount value={counts.shipment_problems} label="shipment problems" variant="bad" />}
          </SideLink>
          <SideLink game={game} to="/$game/repricing" active={nav === "repricing"} icon={<TrendingUp size={18} aria-hidden="true" />} label="Repricing rules">
            {(counts.rules_total ?? 0) > 0 && (
              <span data-variant="muted" className="ml-auto font-mono text-[11px] text-side-muted tabular-nums max-[1099px]:hidden">
                {intcomma(counts.rules_on ?? 0)}/{intcomma(counts.rules_total)}
                <span className="sr-only"> rules on</span>
              </span>
            )}
          </SideLink>
          <SideLink game={game} to="/$game/purchases" active={nav === "purchases"} icon={<ShoppingBag size={18} aria-hidden="true" />} label="Purchases">
            {(counts.lots_to_process ?? 0) > 0 && <NavCount value={counts.lots_to_process} label="lots to process" variant="muted" />}
          </SideLink>
          <SideLink game={game} to="/$game/locations" active={nav === "locations"} icon={<Archive size={18} aria-hidden="true" />} label="Locations" />
          <SideLink game={game} to="/$game/sync" active={nav === "sync"} icon={<RefreshCw size={18} aria-hidden="true" />} label="Sync">
            {counts.pending_changes > 0 && <NavCount value={counts.pending_changes} label="changes to publish" variant="warn" />}
          </SideLink>
        </div>

        <div className="mt-auto flex flex-col gap-1.5 border-t border-side-line px-2 pt-3.5 text-xs max-[1099px]:items-center max-[1099px]:px-0">
          <PlainLink
            to="/$game/account"
            params={{ game }}
            current={nav === "profile"}
            className="-mx-2 mb-1.5 flex items-center gap-2.5 rounded-md p-2 no-underline hover:bg-side-hover aria-[current=page]:bg-side-active max-[1099px]:mx-0"
          >
            <span
              className="inline-flex size-[30px] flex-none items-center justify-center rounded-full bg-line-hover text-xs font-semibold text-white"
              aria-hidden="true"
            >
              {initials(user)}
            </span>
            <span className={cn("flex min-w-0 flex-col", COMPACT)}>
              <span className="truncate text-[13px] font-medium text-white">{user.full_name || user.username}</span>
              <span className="truncate text-[11.5px] text-side-muted">{user.shop_name || `@${user.username}`}</span>
            </span>
          </PlainLink>
          {markets.map((m) => <MarketRow key={m.code} market={m} />)}
          {/* The UI's version (package.json, released on its own). */}
          <span className="pt-1.5 text-[11px] text-side-muted max-[1099px]:hidden">CardLedger · v{__UI_VERSION__}</span>
        </div>
      </TooltipProvider>
    </nav>
  );
}

/** A marketplace in the sidebar footer: its sync state (the extension syncs it, from its own popup). */
function MarketRow({ market: m }: { market: MarketStatus }) {
  const text = `${m.name} ${MARKET_STATE[m.status].text}`;
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <div className="flex items-center gap-2 max-[1099px]:py-1" data-status={m.status}>
          <span className={cn("size-2 flex-none rounded-full", MARKET_STATE[m.status].dot)} aria-hidden="true" />
          <span className="flex max-[1099px]:hidden"><MarketBadge market={m.code} /></span>
          <span className={cn("min-w-0 truncate text-white", COMPACT)}>{text}</span>
        </div>
      </TooltipTrigger>
      <TooltipContent side="right" className="min-[1100px]:hidden">{text}</TooltipContent>
    </Tooltip>
  );
}

/** The sidebar's pages, all under the game. */
type SideTo =
  | "/$game/overview" | "/$game/inventory" | "/$game/catalog" | "/$game/sale" | "/$game/orders" | "/$game/shipments"
  | "/$game/repricing" | "/$game/purchases" | "/$game/locations" | "/$game/reports" | "/$game/sync";

type SideLinkProps = { game: string; to: SideTo; active: boolean; icon: ReactNode; label: string; children?: ReactNode };

/** A section: its icon and name, then its counter; under 1100px only the icon, the name in a tooltip. */
function SideLink({ game, to, active, icon, label, children }: SideLinkProps) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <PlainLink
          className="relative flex items-center gap-2.5 rounded-md px-3 py-2 text-[13.5px] text-side-fg no-underline hover:bg-side-hover hover:text-white aria-[current=page]:bg-side-active aria-[current=page]:text-white max-[1099px]:justify-center max-[1099px]:px-0 max-[1099px]:py-2.5"
          to={to}
          params={{ game }}
          current={active}
        >
          {icon}
          <span className={COMPACT}>{label}</span>
          {children}
        </PlainLink>
      </TooltipTrigger>
      <TooltipContent side="right" className="min-[1100px]:hidden">{label}</TooltipContent>
    </Tooltip>
  );
}

/**
 * A counter: grey mono for totals ("muted": copies, live listings), an amber badge for orders to pack ("gold"), a
 * blue one for changes to publish ("warn"), a red one for shipment problems ("bad").
 */
function NavCount({ value, label, variant }: { value: number; label: string; variant: "muted" | "gold" | "warn" | "bad" }) {
  return (
    <span
      data-variant={variant}
      className={cn(
        "ml-auto",
        variant === "muted"
          ? "font-mono text-[11px] text-side-muted tabular-nums max-[1099px]:hidden"
          : "rounded-[10px] px-[7px] py-px text-[11px] font-semibold max-[1099px]:absolute max-[1099px]:top-0.5 max-[1099px]:right-0.5 max-[1099px]:px-[5px] max-[1099px]:text-[10px]",
        variant === "gold" && "bg-counter text-counter-foreground",
        variant === "warn" && "bg-primary text-primary-foreground",
        variant === "bad" && "bg-danger text-white",
      )}
    >
      {intcomma(value)}
      <span className="sr-only"> {label}</span>
    </span>
  );
}
