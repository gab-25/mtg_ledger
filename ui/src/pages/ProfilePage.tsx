import { useQuery } from "@tanstack/react-query";
import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import { useCommittedLocation, useNavigationCount } from "@/router/location";
import { fieldErrors, useAction } from "../actions";
import { getSettings, updateProfile, updateSettings, type MarketStatus, type Me, type SellerSettings } from "../api/account";
import { getChoices } from "../api/collection";
import Field, { ChoiceSelect, Errors } from "../components/Field";
import MarketBadge, { marketName, type Market } from "../components/MarketBadge";
import StatusPill, { type Tone } from "../components/StatusPill";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { RadioChip, RadioGroup } from "@/components/ui/radio-group";
import { ALL } from "@/components/ui/select";
import { FORM_GRID, HINT } from "@/lib/styles";
import { cn } from "@/lib/utils";
import PageState from "../components/PageState";
import { TIME_ZONE, naturaltime } from "../format";
import { useDocumentTitle } from "../hooks/useDocumentTitle";
import { useMe } from "../hooks/useMe";
import { THEMES, useTheme, type Theme } from "../theme";

/** A boxed section of the account pages (mockup "Account"): surface, 1px line, 8px corners. */
const BOX = "rounded-lg border border-line bg-card";
/** The head of a BOX: title and explanation on the left, status or action on the right, a line under it. */
const BOX_HEAD = "flex flex-wrap items-center justify-between gap-3 border-b border-line px-5 py-4";
const BOX_TITLE = "m-0 text-[15px] font-semibold";
const BOX_SUB = "text-[13px] text-muted-foreground";
/** A settings row: label and explanation on the left, the action on the right (rows are separated by a line). */
const ROW = "flex flex-wrap items-center gap-4 py-3.5";
/** The list of ROWs of a BOX. */
const ROWS = "px-5 [&>*+*]:border-t [&>*+*]:border-line";
const ROW_TEXT = "flex min-w-0 flex-[1_1_200px] flex-col gap-0.5";
const ROW_LABEL = "text-sm font-medium";
const ROW_SUB = "text-[12.5px] text-muted-foreground";

/**
 * The frame of the account page, one page for everything (single user: no business details, team or billing): the
 * title and its explanation, then the sections.
 */
function AccountShell({ children }: { children: ReactNode }) {
  return (
    <>
      <header className="flex flex-col gap-1">
        <h1 className="m-0 text-[22px] font-semibold tracking-[-.01em]">Account</h1>
        <p className="m-0 text-[13px] text-muted-foreground">
          Your profile and how CardLedger talks to your markets.
        </p>
      </header>
      <div className="flex max-w-[920px] min-w-0 flex-col gap-4">{children}</div>
    </>
  );
}

/** accounts/profile.html, after the "Account" board. */
export default function ProfilePage() {
  useDocumentTitle("Account");
  const me = useMe();
  if (!me.data) return <PageState error={me.error} />;
  return <Profile me={me.data} />;
}

/** Scrolls to the element named in the URL hash, also when the same link is followed again. */
function useScrollToHash() {
  const hash = useCommittedLocation((l) => l.hash); // without the "#"
  // A same-URL navigation keeps the history key, so it is the count of navigations that says the link was followed again.
  const navigations = useNavigationCount();
  useEffect(() => {
    if (hash) document.getElementById(hash)?.scrollIntoView();
  }, [hash, navigations]);
  return hash;
}

function initials(user: Me["user"]) {
  const words = user.full_name.trim().split(/\s+/).filter(Boolean);
  if (!words.length) return user.username.slice(0, 1).toUpperCase();
  return words.slice(0, 2).map((w) => w[0]).join("").toUpperCase();
}

function Avatar({ user, className }: { user: Me["user"]; className?: string }) {
  return (
    <span
      className={cn("inline-flex flex-none items-center justify-center rounded-full bg-brand-bg font-semibold text-brand", className)}
      aria-hidden="true"
    >
      {initials(user)}
    </span>
  );
}

const handle = (user: Me["user"]) => `@${user.username}${user.is_staff ? " · admin" : ""}`;

const monthYear = new Intl.DateTimeFormat("en-US", { month: "long", year: "numeric", timeZone: TIME_ZONE });
const memberSince = (user: Me["user"]) => `Member since ${monthYear.format(new Date(user.date_joined))}`;

/* ---------------------------------------------------------------- desktop */

function Profile({ me }: { me: Me }) {
  const { user } = me;
  useScrollToHash();

  return (
    <AccountShell>
      <section id="profile" className={cn(BOX, "scroll-mt-6")} aria-label="Profile">
        <div className="flex flex-wrap items-center gap-4 border-b border-line px-5 py-4">
          <Avatar user={user} className="size-14 text-xl" />
          <div className="flex min-w-0 flex-[1_1_200px] flex-col gap-0.5">
            <h2 className="m-0 text-base font-semibold">{user.full_name || user.username}</h2>
            <span className="text-[13px] text-muted-foreground">
              {user.shop_name && <>{user.shop_name} · </>}{memberSince(user)}
            </span>
            <span className="font-mono text-[12.5px] text-muted-foreground">{handle(user)}</span>
          </div>
        </div>
        <DetailsForm user={user} className="p-5" />
      </section>

      <section id="markets" className={cn(BOX, "scroll-mt-6")} aria-labelledby="markets-title">
        <div className={BOX_HEAD}>
          <div className="flex flex-col gap-0.5">
            <h2 id="markets-title" className={BOX_TITLE}>Connected markets</h2>
            <span className={BOX_SUB}>One shared stock. Synced from the Sync page.</span>
          </div>
        </div>
        <div className={ROWS}>
          {(["ct", "cm"] as const).map((code) => {
            const market = marketOf(me, code);
            return (
              <div key={code} id={code === "ct" ? "cardtrader" : "cardmarket"} className="scroll-mt-6" role="group"
                aria-label={`${market.name} connection`}>
                <MarketRow market={market} />
              </div>
            );
          })}
        </div>
        <SellingSettings />
      </section>

      <section id="preferences" className={cn(BOX, "flex scroll-mt-6 flex-col gap-4 px-5 py-4")} aria-labelledby="preferences-title">
        <h2 id="preferences-title" className={BOX_TITLE}>Preferences</h2>
        <div className="flex flex-wrap items-center justify-between gap-4">
          <div className="flex flex-[1_1_200px] flex-col gap-0.5">
            <span id="theme-label" className="text-[13.5px] text-text-3">Theme</span>
            <span className={ROW_SUB}>System follows your device. Saved in this browser.</span>
          </div>
          <ThemeControl className="w-full max-w-[320px]" />
        </div>
        <ListingDefaults />
      </section>

    </AccountShell>
  );
}

/** A market of Connected markets (mockup "Account"): badge, name and seller handle, sync state. */
function MarketRow({ market }: { market: MarketStatus }) {
  return (
    <div className={ROW} data-market={market.code}>
      <MarketBadge market={market.code} className="size-10 rounded-lg text-sm" />
      <div className={ROW_TEXT}>
        <span className="text-sm font-semibold">
          {market.name}
          {market.handle && <span className="ml-1 font-mono text-[12.5px] font-normal text-muted-foreground">{market.handle}</span>}
        </span>
        <span className={ROW_SUB}>{marketSub(market)}</span>
      </div>
      <MarketPill status={market.status} />
    </div>
  );
}

/* ---------------------------------------------------------------- markets */

/** A market of /api/me/, or a "not connected" one when the API does not list it. */
function marketOf(me: Me, code: Market): MarketStatus {
  return me.markets.find((m) => m.code === code)
    ?? { code, name: marketName(code), connected: false, status: "off", last_sync: null, handle: "" };
}

const MARKET_STATE: Record<MarketStatus["status"], { tone: Tone; text: string; dot: string }> = {
  ok: { tone: "ok", text: "Synced", dot: "bg-ok" },
  error: { tone: "bad", text: "Sync error", dot: "bg-danger" },
  never: { tone: "info", text: "Never synced", dot: "bg-line-hover" },
  off: { tone: "off", text: "Not connected", dot: "bg-line-hover" },
};

function MarketPill({ status }: { status: MarketStatus["status"] }) {
  const state = MARKET_STATE[status];
  return (
    <StatusPill tone={state.tone} className="rounded-full px-2.5 text-xs">
      <span className="size-[7px] rounded-full bg-current" aria-hidden="true" />
      {state.text}
    </StatusPill>
  );
}

function marketSyncText(market: MarketStatus) {
  const last = market.last_sync ? `Last sync ${naturaltime(market.last_sync)}.` : "Never synced.";
  return market.status === "error" ? `The last sync failed. ${last}` : last;
}

const marketSub = (market: MarketStatus) =>
  market.status === "off" ? "Synced from the Sync page." : marketSyncText(market);

/* ---------------------------------------------------------------- selling settings */

const TOGGLES: { name: "auto_import_orders" | "push_prices" | "hold_below_cost"; label: string; sub: string }[] = [
  { name: "auto_import_orders", label: "Import paid orders automatically", sub: "Paid orders land in “To pack” with one pick list." },
  { name: "push_prices", label: "Push price changes to listings", sub: "Repricing updates your live listings." },
  { name: "hold_below_cost", label: "Hold listings below cost", sub: "Never list a copy for less than you paid for it." },
];

const useSettings = () => useQuery({ queryKey: ["settings"], queryFn: getSettings });
/** Saved at once, like the mockup's switches: the messages show here without scrolling the page to the top. */
const useSaveSettings = () => useAction((data: Partial<SellerSettings>) => updateSettings(data), { navigates: true });

/** The selling switches (mockup "Connected markets"), each saved when flipped. */
function SellingSettings() {
  const settings = useSettings();
  const save = useSaveSettings();
  return (
    <div id="selling" role="group" aria-label="Selling settings"
      className="scroll-mt-6 border-t border-line px-5 [&>*+*]:border-t [&>*+*]:border-line">
      {settings.data ? (
        TOGGLES.map((t) => (
          <div key={t.name} className="flex items-center gap-4 py-3">
            <div className={ROW_TEXT}>
              <span className={ROW_LABEL}>{t.label}</span>
              <span className={ROW_SUB}>{t.sub}</span>
            </div>
            <Switch label={t.label} checked={settings.data[t.name]} disabled={save.isPending}
              onChange={(value) => save.mutate({ [t.name]: value })} />
          </div>
        ))
      ) : (
        <p className={cn(HINT, "m-0 py-3")}>{settings.error ? "The selling settings could not be loaded." : "Loading…"}</p>
      )}
    </div>
  );
}

/** A switch (mockup toggles): a button with role="switch". */
function Switch({ label, checked, disabled, onChange }: { label: string; checked: boolean; disabled?: boolean; onChange: (value: boolean) => void }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={cn(
        "flex h-6 w-10 flex-none cursor-pointer rounded-full border-0 p-0.5 transition-colors disabled:cursor-default disabled:opacity-70",
        checked ? "justify-end bg-primary" : "justify-start bg-line-hover",
      )}
    >
      <span className="size-5 rounded-full bg-white shadow-sm" aria-hidden="true" />
    </button>
  );
}

const ROUNDINGS: [string, string][] = [[ALL, "Default (€0.05)"], ["0.05", "€0.05"], ["0.10", "€0.10"], ["0.50", "€0.50"], ["1.00", "€1.00"]];

/** Default condition and price rounding (mockup "Preferences"), saved when chosen. */
function ListingDefaults() {
  const settings = useSettings();
  const choices = useQuery({ queryKey: ["choices"], queryFn: getChoices });
  const save = useSaveSettings();
  if (!settings.data) return null;
  const conditions: [string, string][] = [...(choices.data?.conditions ?? [])];
  if (!conditions.some(([v]) => v === settings.data.default_condition)) {
    conditions.unshift([settings.data.default_condition, settings.data.default_condition]);
  }
  const row = "flex items-center justify-between gap-3";
  return (
    <>
      <div className={row}>
        <Label htmlFor="id_settings-default_condition" className="text-[13.5px] font-normal text-text-3">Default condition</Label>
        <ChoiceSelect id="id_settings-default_condition" value={settings.data.default_condition} options={conditions}
          className="w-auto min-w-[160px]" onChange={(value) => save.mutate({ default_condition: value })} />
      </div>
      <div className={row}>
        <Label htmlFor="id_settings-price_rounding" className="text-[13.5px] font-normal text-text-3">Price rounding</Label>
        <ChoiceSelect id="id_settings-price_rounding" value={settings.data.price_rounding || ALL} options={ROUNDINGS}
          className="w-auto min-w-[160px]" onChange={(value) => save.mutate({ price_rounding: value === ALL ? "" : value })} />
      </div>
    </>
  );
}

/* ---------------------------------------------------------------- shared parts */

const THEME_LABELS: Record<Theme, string> = { light: "Light", dark: "Dark", system: "System" };

/** Light, dark or the device's setting as a segmented control: kept in this browser, not on the account. */
function ThemeControl({ className }: { className?: string }) {
  const [theme, setTheme] = useTheme();
  return (
    <RadioGroup
      aria-labelledby="theme-label"
      className={cn("grid grid-cols-3 gap-0 rounded-lg bg-muted p-[3px]", className)}
      value={theme}
      onValueChange={(value) => setTheme(value as Theme)}
    >
      {THEMES.map((t) => (
        <RadioChip
          key={t}
          value={t}
          className={cn(
            "min-w-0 border-0 bg-transparent text-text-3 data-[state=checked]:border-0 data-[state=checked]:bg-card data-[state=checked]:text-foreground data-[state=checked]:shadow-sm",
            "min-h-8 rounded-md",
          )}
        >
          {THEME_LABELS[t]}
        </RadioChip>
      ))}
    </RadioGroup>
  );
}

function DetailsForm({ user, className }: { user: Me["user"]; className?: string }) {
  const [fields, setFields] = useState({
    first_name: user.first_name, last_name: user.last_name, email: user.email,
    shop_name: user.shop_name,
  });
  const save = useAction(updateProfile);
  const errors = (name: string) => fieldErrors(save.error, name);
  const set = (name: keyof typeof fields) => (e: { target: { value: string } }) => setFields({ ...fields, [name]: e.target.value });

  function submit(e: FormEvent) {
    e.preventDefault();
    save.mutate(fields);
  }

  return (
    <form method="post" aria-label="Personal details" noValidate onSubmit={submit}
      className={cn("m-0 flex flex-col gap-4", className)}>
      <Errors errors={errors("non_field_errors")} />
      <div className={FORM_GRID}>
        <Field label="First name" id="id_profile-first_name" errors={errors("first_name")}>
          <Input type="text" name="first_name" id="id_profile-first_name" maxLength={150} value={fields.first_name}
            onChange={set("first_name")} />
        </Field>
        <Field label="Last name" id="id_profile-last_name" errors={errors("last_name")}>
          <Input type="text" name="last_name" id="id_profile-last_name" maxLength={150} value={fields.last_name}
            onChange={set("last_name")} />
        </Field>
        <Field label="Email address" id="id_profile-email" errors={errors("email")} wide>
          <Input type="email" name="email" id="id_profile-email" maxLength={254} value={fields.email} onChange={set("email")} />
        </Field>
        <Field label="Shop name" id="id_profile-shop_name" errors={errors("shop_name")}>
          <Input type="text" name="shop_name" id="id_profile-shop_name" maxLength={120} autoComplete="organization"
            value={fields.shop_name} onChange={set("shop_name")} />
        </Field>
        <div className="col-span-full flex flex-col gap-1.5">
          <Label htmlFor="username">Username</Label>
          <Input type="text" id="username" value={user.username} readOnly aria-describedby="username-help" />
          <span className="text-xs text-muted-foreground" id="username-help">Used to sign in. Ask an administrator to change it.</span>
        </div>
      </div>
      <div className="flex justify-end">
        <Button type="submit" variant="primary" disabled={save.isPending}>Save details</Button>
      </div>
    </form>
  );
}
