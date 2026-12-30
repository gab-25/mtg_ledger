import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { ApiError } from "../api/client";
import * as api from "../api/locations";
import { mockMe, renderPage } from "../test/renderPage";
import { usedPct } from "./LocationsPage";

vi.mock("../api/account");
vi.mock("../api/locations");

const A2 = { id: 1, code: "A2·19", capacity: 100, used: 88, free: 12, note: "Binder, rares" };
const B3 = { id: 2, code: "B3", capacity: 2000, used: 1940, free: 60, note: "" };
const LOOSE = { id: null, code: "SHELF", capacity: null, used: 7, free: null, note: "" };

beforeEach(() => {
  mockMe();
  vi.mocked(api.getLocations).mockResolvedValue({ results: [A2, B3, LOOSE] });
});

const rowOf = (code: string) => screen.getByRole("link", { name: code }).closest("tr")!;

describe("LocationsPage", () => {
  it("lists the locations: capacity, used, free with a bar warning when almost full, note", async () => {
    renderPage("/mtg/locations");
    expect(await screen.findByRole("heading", { name: "Locations" })).toBeInTheDocument();
    expect(document.title).toBe("Locations · MTG Ledger");
    expect(screen.getByRole("link", { name: "A2·19" })).toHaveAttribute("href", `/mtg/inventory?location=${encodeURIComponent("A2·19")}`);
    const a2 = within(rowOf("A2·19"));
    expect(a2.getByRole("spinbutton", { name: "Capacity of A2·19" })).toHaveValue(100);
    expect(a2.getByText("88")).toBeInTheDocument();
    expect(a2.getByText("12 free")).toBeInTheDocument();
    expect(a2.getByRole("meter")).toHaveAttribute("data-tone", "ok");
    expect(a2.getByText("Binder, rares")).toBeInTheDocument();
    const b3 = within(rowOf("B3"));
    expect(b3.getByRole("meter")).toHaveAttribute("data-tone", "warn");
    expect(b3.getByRole("meter")).toHaveAttribute("aria-valuenow", "97");
    const loose = within(rowOf("SHELF"));
    expect(loose.queryByRole("meter")).toBeNull();
    expect(loose.queryByRole("button", { name: "Delete SHELF" })).toBeNull();
    expect(screen.getByText("3 locations · 2,035 copies stored")).toBeInTheDocument();
  });

  it("adds a location", async () => {
    vi.mocked(api.createLocation).mockResolvedValue({ messages: [{ level: "success", text: "Added location C1." }] });
    renderPage("/mtg/locations");
    const form = await screen.findByRole("form", { name: "Add location" });
    await userEvent.type(within(form).getByLabelText("Code"), " C1 ");
    await userEvent.type(within(form).getByLabelText("Capacity"), "500");
    await userEvent.click(within(form).getByRole("button", { name: "Add location" }));
    expect(api.createLocation).toHaveBeenCalledWith({ code: "C1", capacity: 500, note: "" });
    expect(await screen.findByText("Added location C1.")).toBeInTheDocument();
    await waitFor(() => expect(within(form).getByLabelText("Code")).toHaveValue(""));
  });

  it("shows field errors when adding", async () => {
    vi.mocked(api.createLocation).mockRejectedValue(new ApiError("x", 400, "invalid", undefined, { code: ["You already have this location."] }));
    renderPage("/mtg/locations");
    const form = await screen.findByRole("form", { name: "Add location" });
    await userEvent.type(within(form).getByLabelText("Code"), "B3");
    await userEvent.click(within(form).getByRole("button", { name: "Add location" }));
    expect(await within(form).findByText("You already have this location.")).toBeInTheDocument();
  });

  it("edits the capacity in place; a location known only from the items gets created", async () => {
    vi.mocked(api.updateLocation).mockResolvedValue({ messages: [] });
    vi.mocked(api.createLocation).mockResolvedValue({ messages: [] });
    renderPage("/mtg/locations");
    const capacity = await screen.findByRole("spinbutton", { name: "Capacity of A2·19" });
    await userEvent.clear(capacity);
    await userEvent.type(capacity, "120{Enter}");
    expect(api.updateLocation).toHaveBeenCalledWith(1, { capacity: 120 });
    const shelf = screen.getByRole("spinbutton", { name: "Capacity of SHELF" });
    await userEvent.type(shelf, "40");
    await userEvent.tab();
    expect(api.createLocation).toHaveBeenCalledWith({ code: "SHELF", capacity: 40, note: "" });
  });

  it("deletes after confirming and shows the server's refusal", async () => {
    vi.mocked(api.deleteLocation).mockRejectedValue(new ApiError("B3 still holds 1,940 copies: move them first.", 400, "invalid"));
    vi.stubGlobal("confirm", vi.fn().mockReturnValue(true));
    renderPage("/mtg/locations");
    await userEvent.click(within(await screen.findByRole("table")).getByRole("button", { name: "Delete B3" }));
    expect(window.confirm).toHaveBeenCalledWith("Delete location B3?");
    expect(api.deleteLocation).toHaveBeenCalledWith(2);
    expect(await screen.findByText("B3 still holds 1,940 copies: move them first.")).toBeInTheDocument();
  });

  it("sorts by Used from its header", async () => {
    const user = userEvent.setup();
    renderPage("/mtg/locations");
    await user.click(await screen.findByRole("button", { name: /^Used, / }));
    await user.click(await screen.findByRole("button", { name: "Descending" }));
    await waitFor(() => expect(api.getLocations).toHaveBeenLastCalledWith(new URLSearchParams("ordering=-used")));
  });

  it("filters by code and by free slots from the headers", async () => {
    const user = userEvent.setup();
    renderPage("/mtg/locations");
    await user.click(await screen.findByRole("button", { name: /^Location, / }));
    await user.type(await screen.findByRole("textbox", { name: "Location" }), "b");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(api.getLocations).toHaveBeenLastCalledWith(new URLSearchParams("code=b")));
    expect(screen.getByText("Location: b")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: /^Free, / }));
    await user.type(await screen.findByLabelText("Min"), "10");
    await user.click(screen.getByRole("button", { name: "Apply" }));
    await waitFor(() => expect(api.getLocations).toHaveBeenLastCalledWith(new URLSearchParams("code=b&free_min=10")));
  });

  it("the summary line counts every location, not the filtered rows", async () => {
    vi.mocked(api.getLocations).mockImplementation(async (params) => ({ results: params?.size ? [B3] : [A2, B3, LOOSE] }));
    renderPage("/mtg/locations?code=b");
    expect(await screen.findByText("3 locations · 2,035 copies stored")).toBeInTheDocument();
    expect(within(screen.getByRole("table")).getAllByRole("row")).toHaveLength(2);
  });

  it("no locations for a filter keep the headers and the chips", async () => {
    vi.mocked(api.getLocations).mockResolvedValue({ results: [] });
    renderPage("/mtg/locations?note=zzz");
    expect(await screen.findByText("No locations match the filters.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /^Note, / })).toBeInTheDocument();
    expect(screen.getByText("Note: zzz")).toBeInTheDocument();
  });

  it("usedPct", () => {
    expect(usedPct({ capacity: 200, used: 190 })).toBe(95);
    expect(usedPct({ capacity: null, used: 3 })).toBeNull();
  });
});
