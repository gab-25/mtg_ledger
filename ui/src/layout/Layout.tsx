import type { ReactNode } from "react";
import { Outlet } from "@tanstack/react-router";
import { PlainLink } from "@/router/PlainLink";
import { useCommittedLocation } from "@/router/location";
import { Archive, BarChart3, BookOpen, Boxes, LayoutDashboard, RefreshCw, ShoppingBag, Settings, ShoppingCart, Tag, TrendingUp, Truck } from "lucide-react";
import { cn } from "@/lib/utils";
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "@/components/ui/tooltip";
import type { Me, MarketStatus } from "../api/account";
import MarketBadge from "../components/MarketBadge";
import PageState from "../components/PageState";
import { Logo, Wordmark } from "../components/icons";
import { intcomma } from "../format";
import { useMe } from "../hooks/useMe";
import { Messages } from "../notifications";

type Section = "overview" | "collection" | "sale" | "catalog" | "orders" | "shipments" | "repricing" | "purchases" | "reports" | "locations" | "sync" | "settings" | null;

/** Which sidebar link a page belongs to (base.html's "nav"), from the path's first segment. */
export function section(pathname: string): Section {
  const first = pathname.replace(/^\/+/, "").split("/")[0];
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
  if (first === "settings") return "settings";
  return null;
}

/** Orders waiting to be packed (or picked); an older backend only sends orders to ship. */
export const toPack = (counts: Me["counts"]) => counts.orders_to_pack ?? counts.orders_to_ship;

/** What the sidebar says of a marketplace's sync, and the colour of its dot. */
const MARKET_STATE: Record<MarketStatus["status"], { text: string; dot: string }> = {
  ok: { text: "synced", dot: "bg-ok" },
  error: { text: "sync error", dot: "bg-danger" },
  never: { text: "never synced", dot: "bg-line-hover" },
  off: { text: "not connected", dot: "bg-line-hover" },
};

/**
 * base.html: the dark sidebar (sections with counters, Settings, the marketplaces' sync), messages, then the page.
 */
export default function Layout({ children }: { children?: ReactNode }) {
  const { data: me, error } = useMe();
  // The page on screen's, not the one a navigation is loading.
  const nav = section(useCommittedLocation((l) => l.pathname));
  if (!me) {
    return <PageState error={error} />;
  }

  return (
    <div className="flex min-h-screen bg-[linear-gradient(to_right,var(--color-sidebar)_232px,var(--color-background)_232px)] max-[1099px]:bg-[linear-gradient(to_right,var(--color-sidebar)_64px,var(--color-background)_64px)] print:block print:bg-none">
      <Sidebar me={me} nav={nav} />
      <main className="flex min-w-0 flex-1 flex-col gap-7 px-[clamp(16px,3vw,48px)] py-8 print:p-0">
        <Messages />
        {children ?? <Outlet />}
      </main>
    </div>
  );
}

type NavProps = { me: Me; nav: Section };

/** Under 1100px the sidebar is a column of icons (`max-[1099px]:`): names in tooltips, only the alert counters. */
const COMPACT = "max-[1099px]:sr-only";

/** The sidebar: dark in both themes, so its contents take the dark tokens. Under 1100px, a column of icons. */
function Sidebar({ me, nav }: NavProps) {
  const { user, counts, markets } = me;
  return (
    <nav
      data-theme="dark"
      aria-label="Main navigation"
      className="sticky top-0 z-40 flex h-screen w-[232px] flex-none flex-col gap-5 overflow-y-auto border-r border-side-line bg-sidebar px-3 py-[18px] text-side-fg max-[1099px]:w-16 max-[1099px]:px-2 print:hidden"
    >
      <PlainLink className="flex items-center gap-2.5 px-2 py-1 text-white no-underline hover:text-white max-[1099px]:justify-center max-[1099px]:px-0" to="/overview">
        <Logo size={28} />
        <Wordmark className={cn("text-[15px]", COMPACT)} />
      </PlainLink>
      <TooltipProvider>
        <div className="flex flex-col gap-0.5">
          <SideLink to="/overview" active={nav === "overview"} icon={<LayoutDashboard size={18} aria-hidden="true" />} label="Overview" />
          <SideLink to="/inventory" active={nav === "collection"} icon={<Boxes size={18} aria-hidden="true" />} label="Inventory">
            {counts.copies > 0 && <NavCount value={counts.copies} label="copies" variant="muted" />}
          </SideLink>
          <SideLink to="/catalog" active={nav === "catalog"} icon={<BookOpen size={18} aria-hidden="true" />} label="Catalog" />
          <SideLink to="/sale" active={nav === "sale"} icon={<Tag size={18} aria-hidden="true" />} label="Listings">
            {counts.live_listings > 0 && <NavCount value={counts.live_listings} label="live listings" variant="muted" />}
          </SideLink>
          <SideLink to="/reports" active={nav === "reports"} icon={<BarChart3 size={18} aria-hidden="true" />} label="Reports" />
          <SideLink to="/orders" active={nav === "orders"} icon={<ShoppingCart size={18} aria-hidden="true" />} label="Orders">
            {toPack(counts) > 0 && <NavCount value={toPack(counts)} label="orders to pack" variant="gold" />}
          </SideLink>
          <SideLink to="/shipments" active={nav === "shipments"} icon={<Truck size={18} aria-hidden="true" />} label="Shipments">
            {counts.shipment_problems > 0 && <NavCount value={counts.shipment_problems} label="shipment problems" variant="bad" />}
          </SideLink>
          <SideLink to="/repricing" active={nav === "repricing"} icon={<TrendingUp size={18} aria-hidden="true" />} label="Repricing rules">
            {(counts.rules_total ?? 0) > 0 && (
              <span data-variant="muted" className="ml-auto font-mono text-[11px] text-side-muted tabular-nums max-[1099px]:hidden">
                {intcomma(counts.rules_on ?? 0)}/{intcomma(counts.rules_total)}
                <span className="sr-only"> rules on</span>
              </span>
            )}
          </SideLink>
          <SideLink to="/purchases" active={nav === "purchases"} icon={<ShoppingBag size={18} aria-hidden="true" />} label="Purchases">
            {(counts.lots_to_process ?? 0) > 0 && <NavCount value={counts.lots_to_process} label="lots to process" variant="muted" />}
          </SideLink>
          <SideLink to="/locations" active={nav === "locations"} icon={<Archive size={18} aria-hidden="true" />} label="Locations" />
          <SideLink to="/sync" active={nav === "sync"} icon={<RefreshCw size={18} aria-hidden="true" />} label="Sync">
            {counts.pending_changes > 0 && <NavCount value={counts.pending_changes} label="changes to publish" variant="warn" />}
          </SideLink>
        </div>

        <div className="mt-auto flex flex-col gap-1.5 border-t border-side-line px-2 pt-3.5 text-xs max-[1099px]:items-center max-[1099px]:px-0">
          <div className="-mx-2 mb-1.5 max-[1099px]:mx-0 max-[1099px]:w-full">
            <SideLink to="/settings" active={nav === "settings"} icon={<Settings size={18} aria-hidden="true" />}
              label="Settings" sub={user.shop_name || undefined} />
          </div>
          {markets.map((m) => <MarketRow key={m.code} market={m} />)}
          {/* The app's version (the Cargo workspace's, shared by every part). */}
          <span className="pt-1.5 text-[11px] text-side-muted max-[1099px]:hidden">MTG Ledger · v{__UI_VERSION__}</span>
        </div>
      </TooltipProvider>
    </nav>
  );
}

/** A marketplace in the sidebar footer: its sync state (synced from the Sync page). */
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

/** The sidebar's pages. */
type SideTo =
  | "/overview" | "/inventory" | "/catalog" | "/sale" | "/orders" | "/shipments" | "/repricing" | "/purchases"
  | "/locations" | "/reports" | "/sync" | "/settings";

type SideLinkProps = {
  to: SideTo; active: boolean; icon: ReactNode; label: string;
  /** A small line under the name (the shop name under Settings), hidden with the name under 1100px. */
  sub?: string;
  children?: ReactNode;
};

/** A section: its icon and name, then its counter; under 1100px only the icon, the name in a tooltip. */
function SideLink({ to, active, icon, label, sub, children }: SideLinkProps) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <PlainLink
          className="relative flex items-center gap-2.5 rounded-md px-3 py-2 text-[13.5px] text-side-fg no-underline hover:bg-side-hover hover:text-white aria-[current=page]:bg-side-active aria-[current=page]:text-white max-[1099px]:justify-center max-[1099px]:px-0 max-[1099px]:py-2.5"
          to={to}
          current={active}
        >
          {icon}
          {sub ? (
            <span className={cn("flex min-w-0 flex-col", COMPACT)}>
              <span>{label}</span>
              <span className="truncate text-[11.5px] text-side-muted">{sub}</span>
            </span>
          ) : (
            <span className={COMPACT}>{label}</span>
          )}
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
