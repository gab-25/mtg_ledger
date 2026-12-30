import { chooseOption } from "@/test/select";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../api/scan";
import { candidate, DMU, line, scanPrinting, setup } from "../test/fixtures";
import CardPicker from "./CardPicker";

vi.mock("../api/scan");

const sheoldred = scanPrinting({ id: "mtg:dmu:107", name: "Sheoldred, the Apocalypse", number: "107", expansion: DMU });
const pending = line({
  uuid: "p1", printing: null, language: "", needs_confirmation: true, frame_url: "/api/scan/lines/p1/frame.jpg",
  read_name: "Counterspell",
  candidates: [candidate(), candidate({ id: "mtg:dmr:45:retro", name: "Counterspell", variant: "retro" })],
});

function renderPicker(over: Partial<Parameters<typeof CardPicker>[0]> = {}) {
  const props = { sessionUuid: "s1", line: pending, setup: setup(), defaultSet: "dmr", onDone: vi.fn(), onClose: vi.fn(), ...over };
  render(<CardPicker {...props} />);
  return props;
}

describe("CardPicker", () => {
  beforeEach(() => {
    vi.mocked(api.search).mockResolvedValue({ results: [sheoldred], where: "dmu", warnings: [] });
  });

  it("lists candidates first and preselects the first", () => {
    renderPicker();
    expect(screen.getByRole("dialog", { name: "Which one is it?" })).toBeInTheDocument();
    const options = screen.getAllByRole("radio");
    expect(options).toHaveLength(2);
    expect(options[0]).toBeChecked();
    expect(screen.getByText(/retro/)).toBeInTheDocument();
    expect(screen.getByRole("img", { name: "Captured photo of the card" })).toHaveAttribute("src", pending.frame_url);
  });

  it("doesn't preselect a candidate with a different name and searches the name read", async () => {
    const lotus = line({
      uuid: "p2", printing: null, language: "", needs_confirmation: true, read_name: "Gilded Lotus",
      candidates: [candidate({ id: "mtg:dmr:1", name: "Destroy Evil", number: "1", matches_name: false })],
    });
    renderPicker({ line: lotus });
    expect(screen.getByRole("status")).toHaveTextContent("No candidate is named “Gilded Lotus” — pick one or search.");
    expect(screen.getByLabelText("Search by name")).toHaveValue("Gilded Lotus");
    expect(screen.getByRole("radio", { name: /Destroy Evil/ })).not.toBeChecked();
    expect(screen.getByText("Different card · same number")).toBeInTheDocument();
    await screen.findByRole("radio", { name: /Sheoldred/ });
    expect(api.search).toHaveBeenLastCalledWith("s1", "Gilded Lotus", "dmr");
    for (const radio of screen.getAllByRole("radio")) expect(radio).not.toBeChecked();
    await userEvent.click(screen.getByRole("button", { name: "Confirm and continue" }));
    expect(screen.getByRole("alert")).toHaveTextContent("Pick a card and its language.");
    expect(api.confirmLine).not.toHaveBeenCalled();
  });

  it("offers manual search when the line has no candidates", async () => {
    const none = line({
      uuid: "p3", printing: null, language: "", needs_confirmation: true, read_name: "Sheoldred", candidates: [],
    });
    renderPicker({ line: none });
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    expect(screen.getByLabelText("Search by name")).toHaveValue("Sheoldred");
    expect(screen.getByLabelText("Expansion")).toBeInTheDocument();
    expect(await screen.findByRole("radio", { name: /Sheoldred/ })).not.toBeChecked();
    expect(api.search).toHaveBeenLastCalledWith("s1", "Sheoldred", "dmr");
    await userEvent.click(screen.getByRole("radio", { name: /Sheoldred/ }));
    vi.mocked(api.confirmLine).mockResolvedValue({ line: line(), count: 1 });
    await userEvent.click(screen.getByRole("button", { name: "Confirm and continue" }));
    expect(api.confirmLine).toHaveBeenCalled();
  });

  it("with no candidates and nothing read, invites a search", () => {
    const none = line({ uuid: "p4", printing: null, language: "", needs_confirmation: true, read_name: "", candidates: [] });
    renderPicker({ line: none });
    expect(screen.getByText("Search the card by name.")).toBeInTheDocument();
    expect(screen.getByLabelText("Search by name")).toHaveValue("");
  });

  it("preselects the name match and tags the candidates that only share the number", () => {
    const mixed = line({
      uuid: "p3", printing: null, needs_confirmation: true, read_name: "Counterspell",
      candidates: [candidate(), candidate({ id: "mtg:dmr:2", name: "Destroy Evil", matches_name: false })],
    });
    renderPicker({ line: mixed });
    expect(screen.getByRole("radio", { name: /Counterspell/ })).toBeChecked();
    expect(screen.getByRole("radio", { name: /Destroy Evil/ })).toHaveAccessibleName(/Different card/);
    expect(screen.getAllByText("Different card · same number")).toHaveLength(1);
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    expect(screen.getByLabelText("Search by name")).toHaveValue("");
  });

  it("search shows results", async () => {
    renderPicker();
    await chooseOption(screen.getByLabelText("Expansion"), "DMU · Dominaria United");
    await userEvent.type(screen.getByLabelText("Search by name"), "sheol");
    expect(await screen.findByText("Sheoldred, the Apocalypse")).toBeInTheDocument();
    expect(api.search).toHaveBeenLastCalledWith("s1", "sheol", "dmu");
  });

  it("confirm sends printing_id, language, condition and foil", async () => {
    vi.mocked(api.confirmLine).mockResolvedValue({ line: line(), count: 3 });
    const props = renderPicker();
    await userEvent.click(screen.getAllByRole("radio")[1]);
    await chooseOption(screen.getByLabelText("Language"), "Italian");
    expect(screen.getByRole("dialog")).toBeInTheDocument(); // the menu closed over the picker, which stays open
    expect(screen.getByLabelText("Language")).toHaveTextContent("Italian");
    await chooseOption(screen.getByLabelText("Condition"), "Excellent");
    await userEvent.click(screen.getByLabelText("Foil"));
    await userEvent.click(screen.getByRole("button", { name: "Confirm and continue" }));
    expect(api.confirmLine).toHaveBeenCalledWith("p1", { printingId: "mtg:dmr:45:retro", language: "IT", condition: "EX", foil: true });
    expect(props.onDone).toHaveBeenCalledWith({ line: line(), count: 3 });
  });

  it("requires a card", async () => {
    const props = renderPicker({ line: null });
    await userEvent.click(screen.getByRole("button", { name: "Add card" }));
    expect(screen.getByRole("alert")).toHaveTextContent("Pick a card and its language.");
    expect(api.addManual).not.toHaveBeenCalled();
    expect(props.onDone).not.toHaveBeenCalled();
  });

  it("shows the server error", async () => {
    vi.mocked(api.confirmLine).mockRejectedValue(new Error("Pick a card and its language."));
    renderPicker();
    await userEvent.click(screen.getByRole("button", { name: "Confirm and continue" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Pick a card and its language.");
  });

  it("decide later closes without calling the API", async () => {
    const props = renderPicker();
    await userEvent.click(screen.getByRole("button", { name: "Decide later" }));
    expect(props.onClose).toHaveBeenCalled();
    expect(api.confirmLine).not.toHaveBeenCalled();
  });

  it("manual add calls addManual with the printing id", async () => {
    vi.mocked(api.addManual).mockResolvedValue({ line: line({ printing: sheoldred }), count: 1 });
    const props = renderPicker({ line: null });
    expect(screen.getByRole("dialog", { name: "Search a card" })).toBeInTheDocument();
    expect(screen.queryByLabelText("Condition")).not.toBeInTheDocument();
    await userEvent.type(screen.getByLabelText("Search by name"), "sheol");
    await userEvent.click(await screen.findByRole("radio", { name: /Sheoldred/ }));
    await userEvent.click(screen.getByRole("button", { name: "Add card" }));
    expect(api.addManual).toHaveBeenCalledWith("s1", "mtg:dmu:107", "EN", false);
    expect(props.onDone).toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Back to camera" }));
    expect(props.onClose).toHaveBeenCalled();
  });

  it("confirms a candidate whose id has ':' '/' and '★'", async () => {
    const id = "mtg:sv1/2:25★";
    vi.mocked(api.confirmLine).mockResolvedValue({ line: line(), count: 1 });
    renderPicker({ line: line({ uuid: "p9", printing: null, needs_confirmation: true, read_name: "Lightning Bolt",
      candidates: [candidate({ id, name: "Lightning Bolt", number: "25" })] }) });
    await userEvent.click(screen.getByRole("button", { name: "Confirm and continue" }));
    expect(api.confirmLine).toHaveBeenCalledWith("p9", expect.objectContaining({ printingId: id }));
  });

  it("an option shows number, variant and rarity", () => {
    renderPicker({ line: line({ uuid: "p1", printing: null, needs_confirmation: true, read_name: "Counterspell",
      candidates: [candidate({ id: "mtg:dmr:45:retro", number: "45", variant: "retro", rarity: "Common" })] }) });
    expect(screen.getByRole("radio")).toHaveTextContent("DMR 45 · retro · Common");
  });

  it("keys: a number picks a card, Enter confirms it, R retakes, Escape decides later", async () => {
    vi.mocked(api.confirmLine).mockResolvedValue({ line: line(), count: 1 });
    const props = renderPicker({ onRetake: vi.fn() });
    await userEvent.keyboard("2");
    expect(screen.getAllByRole("radio")[1]).toBeChecked();
    await userEvent.keyboard("{Enter}");
    expect(api.confirmLine).toHaveBeenCalledWith("p1", expect.objectContaining({ printingId: "mtg:dmr:45:retro" }));
    await userEvent.keyboard("r");
    expect(props.onRetake).toHaveBeenCalled();
    await userEvent.keyboard("{Escape}");
    expect(props.onClose).toHaveBeenCalled();
  });

  it("typing in the search doesn't pick a card", async () => {
    renderPicker();
    await userEvent.type(screen.getByLabelText("Search by name"), "2");
    expect(screen.getAllByRole("radio")[0]).toBeChecked();
  });

  it("as the camera's side panel: Discard when given", async () => {
    const onDiscard = vi.fn();
    renderPicker({ variant: "panel", onDiscard });
    expect(screen.getByRole("dialog", { name: "Which one is it?" })).not.toHaveAttribute("aria-modal");
    await userEvent.click(screen.getByRole("button", { name: "Discard" }));
    expect(onDiscard).toHaveBeenCalled();
  });
});
