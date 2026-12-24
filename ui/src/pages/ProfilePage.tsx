import { useQuery } from "@tanstack/react-query";
import { useEffect, useId, useState, type FormEvent, type ReactNode } from "react";
import { useCommittedLocation, useNavigationCount } from "@/router/location";
import { fieldErrors, useAction } from "../actions";
import {
  changePassword, getAccount, getActivity, getSettings, updateProfile, updateSettings, type MarketStatus, type Me, type SellerSettings,
} from "../api/account";
import { getExtensionTokens, pairExtension, revokeExtensionToken, type Pairing } from "../api/extension";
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
import { TIME_ZONE, dateLong, dateTime, naturaltime, time } from "../format";
import { refreshExtension, useExtension } from "../extension";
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
const LINK_BUTTON =
  "inline-flex min-h-9 cursor-pointer items-center border-0 bg-transparent p-0 font-sans text-[13px] font-medium text-brand no-underline hover:underline";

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
          Your profile, how CardLedger talks to your markets and the security of your account.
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
  const hash = useScrollToHash();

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
            <span className={BOX_SUB}>One shared stock. The CardLedger extension syncs each market when you press Sync in its popup.</span>
          </div>
        </div>
        <div className={ROWS}>
          <ExtensionPanel me={me} />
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

      <Security openPassword={hash === "password"} />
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

/* ---------------------------------------------------------------- security */

/**
 * Security, after the "AccountSecurity" board (2FA, passkeys and sessions are not there yet): the password, its form
 * opening from "Change" (or from `#password`), and the recent activity. The paired browsers are under Connected markets.
 */
function Security({ openPassword }: { openPassword: boolean }) {
  const account = useQuery({ queryKey: ["account"], queryFn: getAccount });
  const activity = useQuery({ queryKey: ["activity"], queryFn: getActivity });
  const [open, setOpen] = useState(openPassword);
  useEffect(() => {
    if (openPassword) setOpen(true);
  }, [openPassword]);
  const panel = useId();
  const events = activity.data?.results;

  return (
    <section id="security" className={cn(BOX, "scroll-mt-6")} aria-labelledby="security-title">
      <div className={BOX_HEAD}>
        <div className="flex flex-col gap-0.5">
          <h2 id="security-title" className={BOX_TITLE}>Security</h2>
          <span className={BOX_SUB}>How you get into CardLedger, and what happened lately.</span>
        </div>
      </div>
      <div className={ROWS}>
        <div id="password" className={cn(ROW, "scroll-mt-6")}>
          <div className={ROW_TEXT}>
            <span className={ROW_LABEL}>Password</span>
            <span className={ROW_SUB}>Change the password you sign in with.</span>
          </div>
          <button type="button" className={LINK_BUTTON} aria-expanded={open} aria-controls={panel}
            aria-label={open ? "Cancel password change" : "Change password"} onClick={() => setOpen(!open)}>
            {open ? "Cancel" : "Change"}
          </button>
        </div>
        <div id={panel} hidden={!open} className="py-4">
          {open && (account.data ? <PasswordForm help={account.data.password_help} /> : <PageState error={account.error} />)}
        </div>
        <div id="activity" className="scroll-mt-6 py-3.5" role="group" aria-labelledby="activity-title">
          <div className={ROW_TEXT}>
            <h3 id="activity-title" className={cn(ROW_LABEL, "m-0")}>Recent activity</h3>
            <span className={ROW_SUB}>Sign-ins and sensitive changes to your account.</span>
          </div>
          {events?.length ? (
            <ul className="m-0 mt-2 list-none p-0 [&>li+li]:border-t [&>li+li]:border-line">
              {events.map((e, i) => (
                <li key={`${e.at}-${i}`} className="flex flex-wrap items-center gap-x-4 gap-y-0.5 py-2.5" data-kind={e.kind}>
                  <div className={ROW_TEXT}>
                    <span className="text-[13px] font-medium">{e.text}</span>
                    <span className={ROW_SUB}>
                      {[e.device, e.ip && <span key="ip" className="font-mono">{e.ip}</span>]
                        .filter(Boolean)
                        .flatMap((part, n) => (n ? [" · ", part] : [part]))}
                    </span>
                  </div>
                  <time dateTime={e.at} className="text-[12.5px] whitespace-nowrap text-muted-foreground">{dateTime(e.at)}</time>
                </li>
              ))}
            </ul>
          ) : (
            <p className={cn(HINT, "m-0 mt-2")}>
              {activity.error ? "The activity could not be loaded." : events ? "No recent activity." : "Loading…"}
            </p>
          )}
        </div>
      </div>
    </section>
  );
}

/* ---------------------------------------------------------------- markets and the extension */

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

/** Both markets connect the same way: the extension uses the user's session in a logged-in tab of the market. */
const marketSub = (market: MarketStatus) =>
  market.status === "off"
    ? `Synced by the extension with your ${market.name} session: open a logged-in ${market.name} tab in this browser, then sync.`
    : marketSyncText(market);

const useExtensionTokens = () => useQuery({ queryKey: ["extension-tokens"], queryFn: getExtensionTokens });
const revokeExtensionQuestion = (name: string) =>
  `Unpair “${name}”? That browser stops syncing your markets until it is paired again.`;

/**
 * The CardLedger extension: whether this browser has it (an install hint otherwise), "Pair extension" showing a
 * one-time code to type in it, and the paired browsers with Revoke.
 */
function ExtensionPanel({ me }: { me: Me }) {
  const extension = useExtension();
  const tokens = useExtensionTokens();
  const [pairing, setPairing] = useState<Pairing | null>(null);
  const pair = useAction(() => pairExtension(), { navigates: true });
  const revoke = useAction((id: number) => revokeExtensionToken(id), { navigates: true });
  const devices = (tokens.data ?? []).filter((t) => !t.revoked);

  const [tone, pill]: [Tone, string] = extension.checking ? ["off", "Checking…"]
    : !extension.available ? ["off", "Not installed"]
    : extension.paired ? ["ok", "Paired"]
    : ["warn", "Not paired"];
  const version = extension.version ? ` (version ${extension.version})` : "";
  const sub = extension.checking ? "Looking for the extension in this browser…"
    : !extension.available ? "Not found in this browser. Install the CardLedger extension for Chrome, then pair it here."
    : extension.paired ? `Installed${version} and paired with your account.`
    : `Installed${version}. Pair it with your account to sync.`;
  const seen = me.extension.paired && me.extension.last_seen_at ? ` Last seen ${naturaltime(me.extension.last_seen_at)}.` : "";

  function done() {
    setPairing(null);
    void refreshExtension();
  }

  return (
    <div id="extension" className="scroll-mt-6" role="group" aria-label="CardLedger extension">
      <div className={ROW}>
        <div className={ROW_TEXT}>
          <span className="text-sm font-semibold">CardLedger extension</span>
          <span className={ROW_SUB}>{sub}{seen}</span>
        </div>
        <StatusPill tone={tone} className="rounded-full px-2.5 text-xs">
          <span className="size-[7px] rounded-full bg-current" aria-hidden="true" />
          {pill}
        </StatusPill>
        <Button type="button" variant={extension.paired ? "raised" : "primary"} size="sm" disabled={pair.isPending}
          onClick={() => pair.mutate(undefined, { onSuccess: setPairing })}>
          Pair extension
        </Button>
      </div>

      {pairing && (
        <div role="region" aria-label="Pairing code"
          className="mb-3.5 flex flex-wrap items-center gap-3 rounded-md border border-brand-line bg-brand-bg px-4 py-3">
          <span className="font-mono text-xl font-semibold tracking-[.12em] tabular-nums">{pairing.code}</span>
          <span className="flex-[1_1_220px] text-[12.5px] text-muted-foreground">
            Type this code in the extension (Pair with CardLedger). It expires at {time(pairing.expires_at)}.
          </span>
          <Button type="button" variant="ghost" size="sm" onClick={done}>Done</Button>
        </div>
      )}

      {devices.length > 0 && (
        <ul aria-label="Paired browsers" className="m-0 mb-3.5 list-none rounded-md border border-line p-0 [&>li+li]:border-t [&>li+li]:border-line">
          {devices.map((t) => (
            <li key={t.id} className="flex flex-wrap items-center gap-3 px-3.5 py-2.5">
              <span className="flex min-w-0 flex-[1_1_200px] flex-col gap-0.5">
                <span className="text-[13px] font-medium">{t.name || "Unnamed browser"}</span>
                <span className="text-xs text-muted-foreground">
                  Paired {dateLong(t.created_at)} · {t.last_used_at ? `last used ${naturaltime(t.last_used_at)}` : "never used"}
                </span>
              </span>
              <button type="button" className={cn(LINK_BUTTON, "text-danger")} disabled={revoke.isPending}
                aria-label={`Revoke ${t.name || "Unnamed browser"}`}
                onClick={() => window.confirm(revokeExtensionQuestion(t.name || "Unnamed browser")) && revoke.mutate(t.id)}>
                Revoke
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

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

const NO_PASSWORDS = { old_password: "", new_password1: "", new_password2: "" };

function PasswordForm({ help }: { help: string[] }) {
  const [fields, setFields] = useState(NO_PASSWORDS);
  const save = useAction(changePassword);
  const errors = (name: string) => fieldErrors(save.error, name);
  const set = (name: keyof typeof fields) => (e: { target: { value: string } }) => setFields({ ...fields, [name]: e.target.value });

  function submit(e: FormEvent) {
    e.preventDefault();
    save.mutate(fields, { onSuccess: () => setFields(NO_PASSWORDS) });
  }

  const input = (name: keyof typeof fields, autoComplete: string) => (
    <Input type="password" name={name} id={`id_password-${name}`} autoComplete={autoComplete} value={fields[name]}
      onChange={set(name)} />
  );

  return (
    <form method="post" aria-label="Change password" noValidate onSubmit={submit} className="m-0 flex max-w-[480px] flex-col gap-4">
      <Errors errors={errors("non_field_errors")} />
      <div className="grid grid-cols-1 gap-[18px]">
        <Field label="Old password" id="id_password-old_password" errors={errors("old_password")}>
          {input("old_password", "current-password")}
        </Field>
        <Field label="New password" id="id_password-new_password1" errors={errors("new_password1")}
          help={<ul>{help.map((h) => <li key={h}>{h}</li>)}</ul>}>
          {input("new_password1", "new-password")}
        </Field>
        <Field label="New password confirmation" id="id_password-new_password2" errors={errors("new_password2")}
          help="Enter the same password as before, for verification.">
          {input("new_password2", "new-password")}
        </Field>
      </div>
      <div>
        <Button type="submit" disabled={save.isPending}>Change password</Button>
      </div>
    </form>
  );
}
