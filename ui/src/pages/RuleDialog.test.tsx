import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ApiError } from "../api/client";
import * as collection from "../api/collection";
import * as api from "../api/repricing";
import type { Rule } from "../api/repricing";
import { mockMe, renderPage } from "../test/renderPage";
import { chooseOption } from "../test/select";

vi.mock("../api/account");
vi.mock("../api/repricing");
vi.mock("../api/collection");

const rule = (over: Partial<Rule> = {}): Rule => ({
  id: 1, name: "High value: match trend", kind: "price", markets: "all",
  conditions: [{ field: "condition", op: "in", value: ["NM", "EX"] }, { field: "market", op: "gte", value: "20.00" }],
  reference: "market", adjust_pct: "-2.00", adjust_abs: "0.00", round_to: "", interval_days: null, enabled: true, draft: false,
  position: 1, created_at: "2026-11-01T10:00:00Z", updated_at: "2026-11-01T10:00:00Z",
  stats: { matched: 2140, last_moved: 61, last_blocked: null }, ...over,
});

const RULES: Rule[] = [
  rule(),
  rule({ id: 2, name: "Same net as Cardmarket", markets: "ct", position: 2, conditions: [{ field: "both_markets", op: "eq", value: true }] }),
  rule({ id: 3, name: "Stale stock discount", kind: "over_time", position: 3, enabled: false,
    conditions: [{ field: "listed_days", op: "gte", value: "90" }, { field: "set", op: "in", value: ["MH2", "LTR"] }],
    reference: "current", adjust_pct: "-10.00", round_to: "0.10", interval_days: 30 }),
];

const IMPACT = { matched: 418, moves: 96, up: 32, down: 64 };

const dialog = () => screen.findByRole("dialog", { name: /repricing rule/ });

describe("RuleDialog", () => {
  beforeEach(() => {
    localStorage.clear();
    mockMe();
    vi.mocked(api.getRules).mockResolvedValue({ results: RULES });
    vi.mocked(api.getPreview).mockRejectedValue(new Error("not now"));
    vi.mocked(api.previewRule).mockResolvedValue(IMPACT);
    vi.mocked(api.createRule).mockResolvedValue({ id: 9, messages: [{ level: "success", text: "Rule created." }] });
    vi.mocked(api.updateRule).mockResolvedValue({ messages: [{ level: "success", text: "Rule updated." }] });
    vi.mocked(collection.getChoices).mockResolvedValue({
      conditions: [["M", "Mint"], ["NM", "Near Mint"], ["EX", "Excellent"]],
      languages: [["EN", "English"], ["IT", "Italian"]],
      listing_statuses: [],
    });
  });

  it("+ New rule opens the dialog; the builder's conditions, the price and the position are sent on Save and turn on", async () => {
    renderPage("/mtg/repricing");
    await userEvent.click(await screen.findByRole("link", { name: "+ New rule" }));
    const dlg = await dialog();
    expect(within(dlg).getByRole("heading", { name: "New repricing rule" })).toBeInTheDocument();
    expect(within(dlg).getByText("Any listing (no conditions).")).toBeInTheDocument();
    expect(within(dlg).getByLabelText("Position in the list")).toHaveTextContent("4 · after Stale stock discount");

    await userEvent.type(within(dlg).getByLabelText("Rule name"), "Pokémon chase cards");
    // 1: condition NM or EX (the default field).
    await userEvent.click(within(dlg).getByRole("button", { name: "+ Add condition" }));
    const c1 = within(dlg).getByRole("group", { name: "Condition 1" });
    expect(within(c1).getByLabelText("Condition 1 operator")).toHaveTextContent("is any of");
    await userEvent.click(await within(c1).findByRole("button", { name: "NM" }));
    await userEvent.click(within(c1).getByRole("button", { name: "EX" }));
    expect(within(c1).getByRole("button", { name: "NM" })).toHaveAttribute("aria-pressed", "true");
    // 2: game Pokémon.
    await userEvent.click(within(dlg).getByRole("button", { name: "+ Add condition" }));
    const c2 = within(dlg).getByRole("group", { name: "Condition 2" });
    await chooseOption(within(c2).getByLabelText("Condition 2 field"), "Game");
    await userEvent.click(within(c2).getByRole("button", { name: "Pokémon" }));
    // 3: market price between €15 and €100.
    await userEvent.click(within(dlg).getByRole("button", { name: "+ Add condition" }));
    const c3 = within(dlg).getByRole("group", { name: "Condition 3" });
    await chooseOption(within(c3).getByLabelText("Condition 3 field"), "Market price (€)");
    await chooseOption(within(c3).getByLabelText("Condition 3 operator"), "between");
    await userEvent.type(within(c3).getByLabelText("Condition 3 value from"), "15");
    await userEvent.type(within(c3).getByLabelText("Condition 3 value to"), "100");
    // 4: not foil.
    await userEvent.click(within(dlg).getByRole("button", { name: "+ Add condition" }));
    const c4 = within(dlg).getByRole("group", { name: "Condition 4" });
    await chooseOption(within(c4).getByLabelText("Condition 4 field"), "Foil");
    await userEvent.click(within(c4).getByRole("switch", { name: "Condition 4 value" }));
    expect(c4).toHaveTextContent("No");
    // 5: rarity, then removed.
    await userEvent.click(within(dlg).getByRole("button", { name: "+ Add condition" }));
    await chooseOption(within(dlg).getByLabelText("Condition 5 field"), "Rarity");
    await userEvent.type(within(dlg).getByLabelText("Condition 5 value"), "Hyper Rare");
    await userEvent.click(within(dlg).getByRole("button", { name: "Remove condition 5" }));

    await chooseOption(within(dlg).getByLabelText("Reference"), "Market price (lowest offer)");
    await userEvent.type(within(dlg).getByLabelText("Adjust (%)"), "-3");
    await userEvent.type(within(dlg).getByLabelText("Adjust (€)"), "0.10");
    await chooseOption(within(dlg).getByLabelText("Round to"), "€0.50");
    await chooseOption(within(dlg).getByLabelText("Markets"), "CardTrader");
    await chooseOption(within(dlg).getByLabelText("Position in the list"), "2 · after High value: match trend");
    await userEvent.click(within(dlg).getByRole("button", { name: "Save and turn on" }));

    await waitFor(() => expect(api.createRule).toHaveBeenCalledWith({
      name: "Pokémon chase cards", kind: "price", markets: "ct",
      conditions: [
        { field: "condition", op: "in", value: ["NM", "EX"] },
        { field: "game", op: "in", value: ["pokemon"] },
        { field: "market", op: "between", value: ["15", "100"] },
        { field: "foil", op: "eq", value: false },
      ],
      reference: "market", adjust_pct: "-3", adjust_abs: "0.1", round_to: "0.50", interval_days: null, position: 2,
      enabled: true, draft: false,
    }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(await screen.findByText("Rule created.")).toBeInTheDocument();
   }, 30_000);

  it("Save as draft keeps the rule off; a floor has no interval", async () => {
    renderPage("/mtg/repricing?rule=new");
    const dlg = await dialog();
    await userEvent.type(within(dlg).getByLabelText("Rule name"), "Never below cost");
    await userEvent.click(within(dlg).getByRole("radio", { name: /Floor/ }));
    expect(within(dlg).getByRole("radio", { name: /Floor/ })).toHaveAttribute("aria-checked", "true");
    expect(within(dlg).getByText("Then never let the price go under")).toBeInTheDocument();
    await chooseOption(within(dlg).getByLabelText("Reference"), "Cost");
    await userEvent.type(within(dlg).getByLabelText("Adjust (%)"), "15");
    await userEvent.click(within(dlg).getByRole("button", { name: "Save as draft" }));
    await waitFor(() => expect(api.createRule).toHaveBeenCalledWith({
      name: "Never below cost", kind: "floor", markets: "all", conditions: [], reference: "cost", adjust_pct: "15",
      adjust_abs: "0", round_to: "", interval_days: null, position: 4, enabled: false, draft: true,
    }));
  });

  it("edits a rule: its fields are filled in and sent to the rule", async () => {
    renderPage("/mtg/repricing?rule=3");
    const dlg = await dialog();
    expect(within(dlg).getByRole("heading", { name: "Edit repricing rule" })).toBeInTheDocument();
    expect(within(dlg).getByLabelText("Rule name")).toHaveValue("Stale stock discount");
    expect(within(dlg).getByRole("radio", { name: /Over time/ })).toHaveAttribute("aria-checked", "true");
    expect(within(dlg).queryByLabelText("Reference")).toBeNull();
    expect(within(dlg).getByLabelText("Every (days)")).toHaveValue(30);
    expect(within(dlg).getByLabelText("Adjust (%)")).toHaveValue(-10);
    expect(within(dlg).getByLabelText("Round to")).toHaveTextContent("€0.10");
    expect(within(dlg).getByLabelText("Condition 1 field")).toHaveTextContent("Days listed");
    expect(within(dlg).getByLabelText("Condition 1 operator")).toHaveTextContent("at least");
    expect(within(dlg).getByLabelText("Condition 1 value")).toHaveValue(90);
    expect(within(dlg).getByLabelText("Condition 2 value")).toHaveValue("MH2, LTR");
    expect(within(dlg).getByLabelText("Position in the list")).toHaveTextContent("3 · after Same net as Cardmarket");

    const days = within(dlg).getByLabelText("Every (days)");
    await userEvent.clear(days);
    await userEvent.type(days, "14");
    await userEvent.type(within(dlg).getByLabelText("Condition 2 value"), ", DMU");
    await userEvent.click(within(dlg).getByRole("button", { name: "Save and turn on" }));
    await waitFor(() => expect(api.updateRule).toHaveBeenCalledWith(3, {
      name: "Stale stock discount", kind: "over_time", markets: "all",
      conditions: [{ field: "listed_days", op: "gte", value: "90" }, { field: "set", op: "in", value: ["MH2", "LTR", "DMU"] }],
      reference: "current", adjust_pct: "-10", adjust_abs: "0", round_to: "0.10", interval_days: 14, position: 3,
      enabled: true, draft: false,
    }));
    expect(await screen.findByText("Rule updated.")).toBeInTheDocument();
  });

  it("the impact line asks the server once the form stops changing", async () => {
    renderPage("/mtg/repricing?rule=1");
    const dlg = await dialog();
    const impact = within(dlg).getByRole("status", { name: "Impact" });
    await waitFor(() => expect(impact).toHaveTextContent(
      "Would match 418 listings today and move 96 prices (64 down, 32 up). Floors still apply.",
    ));
    expect(api.previewRule).toHaveBeenCalledTimes(1);
    expect(api.previewRule).toHaveBeenCalledWith(expect.objectContaining({ id: 1, name: "High value: match trend", adjust_pct: "-2", enabled: true }));

    vi.mocked(api.previewRule).mockResolvedValue({ matched: 1, moves: 1, up: 1, down: 0 });
    await userEvent.type(within(dlg).getByLabelText("Adjust (€)"), "5");
    await waitFor(() => expect(impact).toHaveTextContent("Would match 1 listing today and move 1 price (0 down, 1 up)."));
    // Typed in one go: one request for the last state only.
    expect(api.previewRule).toHaveBeenCalledTimes(2);
    expect(api.previewRule).toHaveBeenLastCalledWith(expect.objectContaining({ adjust_abs: "5" }));
  });

  it("shows the server's field errors under the fields and stays open", async () => {
    vi.mocked(api.createRule).mockRejectedValue(new ApiError("x", 400, "invalid", undefined, {
      name: ["This field may not be blank."], conditions: ["Enter a value for every condition."],
    }));
    renderPage("/mtg/repricing?rule=new");
    const dlg = await dialog();
    await userEvent.type(within(dlg).getByLabelText("Rule name"), " x");
    await userEvent.click(within(dlg).getByRole("button", { name: "Save and turn on" }));
    expect(await within(dlg).findByText("This field may not be blank.")).toBeInTheDocument();
    expect(within(dlg).getByText("Enter a value for every condition.")).toBeInTheDocument();
    expect(screen.getByRole("dialog")).toBeInTheDocument();
  });

  it("an unknown rule says it no longer exists", async () => {
    renderPage("/mtg/repricing?rule=99");
    const dlg = await dialog();
    expect(await within(dlg).findByText("This rule no longer exists.")).toBeInTheDocument();
  });
});
