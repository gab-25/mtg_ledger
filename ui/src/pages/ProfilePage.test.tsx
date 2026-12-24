import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Link } from "@tanstack/react-router";
import * as api from "../api/account";
import type { SellerSettings } from "../api/account";
import { ApiError } from "../api/client";
import * as collection from "../api/collection";
import * as ext from "../api/extension";
import { useExtension } from "../extension";
import { me, mockMe, renderPage } from "../test/renderPage";
import { chooseOption } from "../test/select";

vi.mock("../api/account");
vi.mock("../api/collection");
vi.mock("../api/extension");
vi.mock("../extension");

function mockExtension(over: Partial<ReturnType<typeof useExtension>> = {}) {
  vi.mocked(useExtension).mockReturnValue({
    available: false, checking: false, paired: false, version: null, ship: vi.fn(), ...over,
  });
}

const FIVE_MINUTES_AGO = () => new Date(Date.now() - 5 * 60000).toISOString();
/** The user with CardTrader synced five minutes ago. */
const ctSynced = (base = me()) => ({
  ...base,
  markets: base.markets.map((m) => (m.code === "ct" ? { ...m, connected: true, status: "ok" as const, last_sync: FIVE_MINUTES_AGO() } : m)),
});

const SETTINGS: SellerSettings = {
  auto_import_orders: true, push_prices: false, hold_below_cost: false, default_condition: "NM", price_rounding: "",
};


const ok = (text: string) => ({ messages: [{ level: "success" as const, text }] });

beforeEach(() => {
  mockExtension();
  vi.mocked(ext.getExtensionTokens).mockResolvedValue([]);
  vi.mocked(api.getAccount).mockResolvedValue({ password_help: ["Your password must contain at least 8 characters."] });
  vi.mocked(api.getActivity).mockResolvedValue({ results: [] });
  vi.mocked(api.getSettings).mockResolvedValue(SETTINGS);
  vi.mocked(collection.getChoices).mockResolvedValue({
    conditions: [["NM", "Near Mint"], ["EX", "Excellent"]], languages: [], listing_statuses: [],
  });
  mockMe(me({}, {
    username: "gab", first_name: "Gabriele", last_name: "S", full_name: "Gabriele S", email: "gab@example.com",
    is_staff: true, date_joined: "2026-01-05T10:00:00Z", last_login: null,
  }));
});

describe("ProfilePage", () => {
  it("shows the account summary and the forms", async () => {
    renderPage("/mtg/account/");
    expect(await screen.findByRole("heading", { level: 1, name: "Account" })).toBeInTheDocument();
    const summary = screen.getByRole("region", { name: "Profile" });
    expect(within(summary).getByRole("heading", { name: "Gabriele S" })).toBeInTheDocument();
    expect(within(summary).getByText("GS")).toBeInTheDocument();
    expect(within(summary).getByText("@gab · admin")).toBeInTheDocument();
    expect(within(summary).getByText("Member since January 2026")).toBeInTheDocument();
    expect(screen.getByLabelText("First name")).toHaveValue("Gabriele");
    expect(screen.getByLabelText("Email address")).toHaveValue("gab@example.com");
    expect(screen.getByLabelText("Username")).toHaveAttribute("readonly");
    expect(screen.queryByLabelText("Old password")).not.toBeInTheDocument();
    const ct = screen.getByRole("group", { name: "CardTrader connection" });
    expect(within(ct).getByText("Not connected")).toHaveAttribute("data-tone", "off");
    expect(ct).toHaveTextContent("open a logged-in CardTrader tab in this browser, then sync");
    expect(screen.queryByLabelText(/API token/)).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /token|Connect|Settings/ })).not.toBeInTheDocument();
    const markets = screen.getByRole("region", { name: "Connected markets" });
    expect(within(markets).getByRole("group", { name: "CardTrader connection" })).toBeInTheDocument();
    expect(within(markets).queryByText("Coming soon")).not.toBeInTheDocument();
    expect(within(markets).getByText(/open a logged-in Cardmarket tab in this browser/)).toBeInTheDocument();
    expect(within(markets).queryByRole("button", { name: /Connect market/ })).not.toBeInTheDocument();
    expect(document.title).toBe("Account · CardLedger");
  });

  it("chooses the theme: saved in this browser and applied at once", async () => {
    localStorage.clear();
    renderPage("/mtg/account/");
    const theme = await screen.findByRole("radiogroup", { name: "Theme" });
    expect(within(theme).getByRole("radio", { name: "System" })).toBeChecked();
    await userEvent.click(within(theme).getByRole("radio", { name: "Dark" }));
    expect(within(theme).getByRole("radio", { name: "Dark" })).toBeChecked();
    expect(localStorage.getItem("theme")).toBe("dark");
    expect(document.documentElement).toHaveAttribute("data-theme", "dark");
    await userEvent.click(within(theme).getByRole("radio", { name: "Light" }));
    expect(document.documentElement).toHaveAttribute("data-theme", "light");
  });

  it("saves the details; errors stay under the field", async () => {
    vi.mocked(api.updateProfile)
      .mockRejectedValueOnce(new ApiError("x", 400, "invalid", undefined, { email: ["This email is already used by another account."] }))
      .mockResolvedValueOnce(ok("Profile updated."));
    renderPage("/mtg/account/");
    const email = await screen.findByLabelText("Email address");
    await userEvent.clear(email);
    await userEvent.type(email, "other@example.com");
    await userEvent.click(screen.getByRole("button", { name: "Save details" }));
    const error = await screen.findByText("This email is already used by another account.");
    expect(error.closest('[data-slot="field"]')).toContainElement(email);
    await userEvent.click(screen.getByRole("button", { name: "Save details" }));
    expect(await screen.findByText("Profile updated.")).toHaveAttribute("data-variant", "success");
    expect(api.updateProfile).toHaveBeenLastCalledWith({
      first_name: "Gabriele", last_name: "S", email: "other@example.com", shop_name: "",
    });
  });

  it("prefills and saves the shop name (no VAT number); shows the shop name in the card", async () => {
    mockMe(me({}, { username: "gab", full_name: "Gabriele S", first_name: "Gabriele", last_name: "S",
      email: "gab@example.com", shop_name: "Northgate Cards" }));
    vi.mocked(api.updateProfile)
      .mockRejectedValueOnce(new ApiError("x", 400, "invalid", undefined, { shop_name: ["Ensure this field has no more than 120 characters."] }))
      .mockResolvedValueOnce(ok("Profile updated."));
    renderPage("/mtg/account/");
    const shop = await screen.findByLabelText("Shop name");
    expect(screen.queryByLabelText("VAT number")).not.toBeInTheDocument();
    expect(shop).toHaveValue("Northgate Cards");
    expect(shop).toHaveAttribute("maxlength", "120");
    expect(within(screen.getByRole("region", { name: "Profile" })).getByText(/Northgate Cards ·/)).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "Save details" }));
    const error = await screen.findByText("Ensure this field has no more than 120 characters.");
    expect(error.closest('[data-slot="field"]')).toContainElement(shop);
    await userEvent.clear(shop);
    await userEvent.type(shop, "Southgate");
    await userEvent.click(screen.getByRole("button", { name: "Save details" }));
    expect(await screen.findByText("Profile updated.")).toBeInTheDocument();
    expect(api.updateProfile).toHaveBeenLastCalledWith({
      first_name: "Gabriele", last_name: "S", email: "gab@example.com", shop_name: "Southgate",
    });
  });

  it("no shop line in the card without a shop name", async () => {
    renderPage("/mtg/account/");
    expect(await screen.findByLabelText("Shop name")).toHaveValue("");
    expect(screen.queryByText(/ · Member since/)).not.toBeInTheDocument();
  });

  it("security: changes the password from the page and clears the fields", async () => {
    vi.mocked(api.changePassword).mockResolvedValue(ok("Password changed."));
    renderPage("/mtg/account/");
    const security = await screen.findByRole("region", { name: "Security" });
    expect(screen.queryByLabelText("Old password")).not.toBeInTheDocument();
    await userEvent.click(within(security).getByRole("button", { name: "Change password" }));
    expect(await screen.findByText("Your password must contain at least 8 characters.")).toBeInTheDocument();
    await userEvent.type(screen.getByLabelText("Old password"), "old");
    await userEvent.type(screen.getByLabelText("New password"), "N3w-secret");
    await userEvent.type(screen.getByLabelText("New password confirmation"), "N3w-secret");
    await userEvent.click(within(security).getByRole("button", { name: "Change password" }));
    expect(api.changePassword).toHaveBeenCalledWith({ old_password: "old", new_password1: "N3w-secret", new_password2: "N3w-secret" });
    expect(await screen.findByText("Password changed.")).toBeInTheDocument();
    expect(screen.getByLabelText("Old password")).toHaveValue("");
  });

  it("security: #password opens the password form", async () => {
    Element.prototype.scrollIntoView = vi.fn();
    renderPage("/mtg/account#password");
    expect(await screen.findByLabelText("Old password")).toBeInTheDocument();
  });

  it("security: the recent activity with device, IP and date", async () => {
    vi.mocked(api.getActivity).mockResolvedValue({ results: [
      { at: "2026-11-20T07:51:00Z", kind: "login", text: "Sign-in", ip: "93.40.1.2", device: "Chrome on macOS" },
      { at: "2026-11-09T10:00:00Z", kind: "login_failed", text: "Failed sign-in", ip: "185.1.1.1", device: "" },
    ] });
    renderPage("/mtg/account/");
    const activity = await screen.findByRole("group", { name: "Recent activity" });
    const rows = await within(activity).findAllByRole("listitem");
    expect(rows).toHaveLength(2);
    expect(rows[0]).toHaveTextContent("Sign-in");
    expect(rows[0]).toHaveTextContent("Chrome on macOS · 93.40.1.2");
    expect(rows[0]).toHaveTextContent("20 Nov 2026 08:51");
    expect(rows[1]).toHaveTextContent("185.1.1.1");
    expect(rows[1]).not.toHaveTextContent("·");
  });

  it("security: says when there is no activity", async () => {
    renderPage("/mtg/account/");
    expect(await screen.findByText("No recent activity.")).toBeInTheDocument();
  });

  it("selling switches and defaults are saved when changed", async () => {
    vi.mocked(api.updateSettings).mockResolvedValue(ok("Settings saved."));
    renderPage("/mtg/account/");
    const group = await screen.findByRole("group", { name: "Selling settings" });
    const auto = await within(group).findByRole("switch", { name: "Import paid orders automatically" });
    expect(auto).toHaveAttribute("aria-checked", "true");
    expect(within(group).getByRole("switch", { name: "Push price changes to listings" })).toHaveAttribute("aria-checked", "false");
    await userEvent.click(within(group).getByRole("switch", { name: "Hold listings below cost" }));
    expect(api.updateSettings).toHaveBeenLastCalledWith({ hold_below_cost: true });
    expect(await screen.findByText("Settings saved.")).toBeInTheDocument();
    expect(group).toHaveAttribute("id", "selling");
    // The rules always run before a sync: no switch for it.
    expect(within(group).queryByRole("switch", { name: /repricing rules before/i })).toBeNull();

    const condition = screen.getByLabelText("Default condition");
    await vi.waitFor(() => expect(condition).toHaveTextContent("Near Mint"));
    await chooseOption(condition, "Excellent");
    expect(api.updateSettings).toHaveBeenLastCalledWith({ default_condition: "EX" });
    const rounding = screen.getByLabelText("Price rounding");
    expect(rounding).toHaveTextContent("Default (€0.05)");
    await chooseOption(rounding, "€0.05");
    expect(api.updateSettings).toHaveBeenLastCalledWith({ price_rounding: "0.05" });
  });

  it("CardTrader connects like Cardmarket: synced status, no Sync button", async () => {
    mockExtension({ available: true, paired: true });
    mockMe(ctSynced());
    renderPage("/mtg/account/");
    const ct = await screen.findByRole("group", { name: "CardTrader connection" });
    expect(within(ct).getByText("Synced")).toHaveAttribute("data-tone", "ok");
    expect(ct).toHaveTextContent("Last sync 5 minutes ago.");
    // The markets are synced from the extension's popup.
    expect(within(ct).queryByRole("button", { name: /^Sync/ })).not.toBeInTheDocument();
  });

  it("opening #cardtrader scrolls to the section", async () => {
    const scroll = vi.fn();
    Element.prototype.scrollIntoView = scroll;
    renderPage("/mtg/account/#cardtrader");
    await screen.findByRole("group", { name: "CardTrader connection" });
    await vi.waitFor(() => expect(scroll).toHaveBeenCalled());
    expect(scroll.mock.contexts[0]).toHaveAttribute("id", "cardtrader");
  });

  describe("connected markets and the extension", () => {
    it("without the extension: an install hint", async () => {
        renderPage("/mtg/account/");
      const markets = await screen.findByRole("region", { name: "Connected markets" });
      const extension = within(markets).getByRole("group", { name: "CardLedger extension" });
      expect(within(extension).getByText("Not installed")).toHaveAttribute("data-tone", "off");
      expect(extension).toHaveTextContent("Install the CardLedger extension for Chrome");
      expect(within(markets).queryByRole("button", { name: /^Sync/ })).not.toBeInTheDocument();
    });

    it("one row per market with its status and handle", async () => {
      mockExtension({ available: true, paired: true, version: "1.0.0" });
      mockMe({
        ...me(),
        markets: [
          { code: "cm", name: "Cardmarket", connected: true, status: "error", last_sync: FIVE_MINUTES_AGO(), handle: "northgate_cards" },
          { code: "ct", name: "CardTrader", connected: true, status: "never", last_sync: null, handle: "NorthgateCards" },
        ],
        extension: { paired: true, last_seen_at: FIVE_MINUTES_AGO() },
      });
      renderPage("/mtg/account/");
      const markets = await screen.findByRole("region", { name: "Connected markets" });
      const extension = within(markets).getByRole("group", { name: "CardLedger extension" });
      expect(within(extension).getByText("Paired")).toHaveAttribute("data-tone", "ok");
      expect(extension).toHaveTextContent("Installed (version 1.0.0) and paired with your account. Last seen 5 minutes ago.");
      const rows = markets.querySelectorAll("div[data-market]");
      expect([...rows].map((r) => r.getAttribute("data-market"))).toEqual(["ct", "cm"]);
      const [ct, cm] = rows as unknown as HTMLElement[];
      expect(ct).toHaveTextContent("CardTraderNorthgateCards");
      expect(within(ct).getByText("Never synced")).toHaveAttribute("data-tone", "info");
      expect(cm).toHaveTextContent("Cardmarketnorthgate_cards");
      expect(within(cm).getByText("Sync error")).toHaveAttribute("data-tone", "bad");
      expect(cm).toHaveTextContent("The last sync failed. Last sync 5 minutes ago.");
      expect(within(markets).queryByRole("button", { name: /^Sync/ })).not.toBeInTheDocument();
    });

    it("Pair extension shows the one-time code and its expiry", async () => {
      mockExtension({ available: true, paired: false });
        vi.mocked(ext.pairExtension).mockResolvedValue({ code: "ABCD-1234", expires_at: "2026-11-23T10:10:00Z" });
      renderPage("/mtg/account/");
      const extension = await screen.findByRole("group", { name: "CardLedger extension" });
      expect(within(extension).getByText("Not paired")).toHaveAttribute("data-tone", "warn");
      await userEvent.click(within(extension).getByRole("button", { name: "Pair extension" }));
      const code = await within(extension).findByRole("region", { name: "Pairing code" });
      expect(code).toHaveTextContent("ABCD-1234");
      expect(code).toHaveTextContent("It expires at 11:10.");
      await userEvent.click(within(code).getByRole("button", { name: "Done" }));
      expect(within(extension).queryByRole("region", { name: "Pairing code" })).not.toBeInTheDocument();
    });

    it("lists the paired browsers, revoked ones left out, and revokes one", async () => {
        vi.mocked(ext.getExtensionTokens).mockResolvedValue([
        { id: 1, name: "Chrome on Mac", created_at: "2026-11-09T10:00:00Z", last_used_at: null, revoked: false },
        { id: 2, name: "Old laptop", created_at: "2026-10-01T10:00:00Z", last_used_at: null, revoked: true },
      ]);
      vi.mocked(ext.revokeExtensionToken).mockResolvedValue();
      const confirm = vi.fn().mockReturnValue(true);
      vi.stubGlobal("confirm", confirm);
      renderPage("/mtg/account/");
      const list = await screen.findByRole("list", { name: "Paired browsers" });
      const items = within(list).getAllByRole("listitem");
      expect(items).toHaveLength(1);
      expect(items[0]).toHaveTextContent("Chrome on MacPaired 9 Nov 2026 · never used");
      await userEvent.click(within(items[0]).getByRole("button", { name: "Revoke Chrome on Mac" }));
      expect(confirm).toHaveBeenCalledWith("Unpair “Chrome on Mac”? That browser stops syncing your markets until it is paired again.");
      expect(ext.revokeExtensionToken).toHaveBeenCalledWith(1);
    });
  });

  it("one page, no section nav: the anchors scroll to the sections", async () => {
    const scroll = vi.fn();
    Element.prototype.scrollIntoView = scroll;
    renderPage("/mtg/account#preferences");
    expect(await screen.findByRole("region", { name: "Preferences" })).toBeInTheDocument();
    expect(screen.queryByRole("navigation", { name: "Account sections" })).not.toBeInTheDocument();
    expect(screen.getByRole("region", { name: "Security" })).toBeInTheDocument();
    await vi.waitFor(() => expect(scroll.mock.contexts.at(-1)).toHaveAttribute("id", "preferences"));
  });

  it("following the same #anchor link again scrolls again", async () => {
    const scroll = vi.fn();
    Element.prototype.scrollIntoView = scroll;
    renderPage("/mtg/account", <Link to="/$game/account" params={{ game: "mtg" }} hash="cardtrader">Go to CardTrader</Link>);
    const link = await screen.findByRole("link", { name: "Go to CardTrader" });
    await userEvent.click(link);
    await vi.waitFor(() => expect(scroll).toHaveBeenCalledTimes(1));
    expect(scroll.mock.contexts[0]).toHaveAttribute("id", "cardtrader");
    await userEvent.click(link);
    await vi.waitFor(() => expect(scroll).toHaveBeenCalledTimes(2));
    expect(scroll.mock.contexts[1]).toHaveAttribute("id", "cardtrader");
  });
});
