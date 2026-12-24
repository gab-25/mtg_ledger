import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Link } from "@tanstack/react-router";
import * as api from "../api/account";
import type { SellerSettings } from "../api/account";
import { ApiError } from "../api/client";
import * as collection from "../api/collection";
import { me, mockMe, renderPage } from "../test/renderPage";
import { chooseOption } from "../test/select";

vi.mock("../api/account");
vi.mock("../api/collection");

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
    const ct = screen.getByRole("group", { name: "CardTrader connection" });
    expect(within(ct).getByText("Not connected")).toHaveAttribute("data-tone", "off");
    expect(ct).toHaveTextContent("Synced from the Sync page.");
    expect(screen.getByRole("group", { name: "Cardmarket connection" })).toHaveTextContent("Synced from the Sync page.");
    expect(screen.queryByLabelText(/API token/)).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /token|Connect|Settings/ })).not.toBeInTheDocument();
    const markets = screen.getByRole("region", { name: "Connected markets" });
    expect(within(markets).getByRole("group", { name: "CardTrader connection" })).toBeInTheDocument();
    expect(within(markets).queryByText("Coming soon")).not.toBeInTheDocument();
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

  it("saves the shop name (prefilled, no VAT number) and shows it in the card", async () => {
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

  it("no security section: no password change and no activity", async () => {
    renderPage("/mtg/account/");
    await screen.findByRole("heading", { level: 1, name: "Account" });
    expect(screen.queryByRole("region", { name: "Security" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /password/i })).not.toBeInTheDocument();
    expect(screen.queryByText("Recent activity")).not.toBeInTheDocument();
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
    mockMe(ctSynced());
    renderPage("/mtg/account/");
    const ct = await screen.findByRole("group", { name: "CardTrader connection" });
    expect(within(ct).getByText("Synced")).toHaveAttribute("data-tone", "ok");
    expect(ct).toHaveTextContent("Last sync 5 minutes ago.");
    // The markets are synced from the Sync page.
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

  describe("connected markets", () => {
    it("no extension pairing: no pair button, no paired browsers", async () => {
      renderPage("/mtg/account/");
      const markets = await screen.findByRole("region", { name: "Connected markets" });
      expect(within(markets).queryByRole("group", { name: "CardLedger extension" })).not.toBeInTheDocument();
      expect(within(markets).queryByRole("button", { name: /pair|revoke/i })).not.toBeInTheDocument();
      expect(screen.queryByRole("list", { name: "Paired browsers" })).not.toBeInTheDocument();
      expect(markets).not.toHaveTextContent(/extension/i);
      expect(within(markets).queryByRole("button", { name: /^Sync/ })).not.toBeInTheDocument();
    });

    it("one row per market with its status and handle", async () => {
      mockMe({
        ...me(),
        markets: [
          { code: "cm", name: "Cardmarket", connected: true, status: "error", last_sync: FIVE_MINUTES_AGO(), handle: "northgate_cards" },
          { code: "ct", name: "CardTrader", connected: true, status: "never", last_sync: null, handle: "NorthgateCards" },
        ],
      });
      renderPage("/mtg/account/");
      const markets = await screen.findByRole("region", { name: "Connected markets" });
      const rows = markets.querySelectorAll("div[data-market]");
      expect([...rows].map((r) => r.getAttribute("data-market"))).toEqual(["ct", "cm"]);
      const [ct, cm] = rows as unknown as HTMLElement[];
      expect(ct).toHaveTextContent("CardTraderNorthgateCards");
      expect(within(ct).getByText("Never synced")).toHaveAttribute("data-tone", "info");
      expect(cm).toHaveTextContent("Cardmarketnorthgate_cards");
      expect(within(cm).getByText("Sync error")).toHaveAttribute("data-tone", "bad");
      expect(cm).toHaveTextContent("The last sync failed. Last sync 5 minutes ago.");
    });
  });

  it("one page, no section nav: the anchors scroll to the sections", async () => {
    const scroll = vi.fn();
    Element.prototype.scrollIntoView = scroll;
    renderPage("/mtg/account#preferences");
    expect(await screen.findByRole("region", { name: "Preferences" })).toBeInTheDocument();
    expect(screen.queryByRole("navigation", { name: "Account sections" })).not.toBeInTheDocument();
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
