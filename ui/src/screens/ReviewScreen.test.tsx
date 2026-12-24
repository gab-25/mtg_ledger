import { chooseOption } from "@/test/select";
import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useLocation } from "@tanstack/react-router";
import { ApiError } from "../api/client";
import * as api from "../api/scan";
import type { Review } from "../api/types";
import { candidate, line, scanPrinting, session, setup } from "../test/fixtures";
import { Messages } from "../notifications";
import { renderWithRoutes } from "../test/renderPage";
import ReviewScreen from "./ReviewScreen";

vi.mock("../api/scan");

const pendingLine = line({ uuid: "p1", printing: null, needs_confirmation: true, frame_url: "/f.jpg", candidates: [candidate()] });

function review(over: Partial<Review> = {}): Review {
  return { session: session(), lines: [line({ quantity: 2 })], pending: [], copies: 2, unique: 1, ...over };
}

function Loc() {
  return <span data-testid="loc">{useLocation().pathname}</span>;
}

function renderReview(path = "/mtg/scan/s1/review") {
  return renderWithRoutes({
    "/$game/scan/$uuid/review": <ReviewScreen />,
    "/$game/scan/$uuid": <p>camera page</p>,
    "/$game/inventory": <><Messages /><p>collection page</p><Loc /></>,
  }, path);
}

beforeEach(() => {
  vi.mocked(api.getSetup).mockResolvedValue(setup());
  vi.mocked(api.getReview).mockResolvedValue(review());
});

describe("ReviewScreen", () => {
  it("goes to the game of the session", async () => {
    vi.mocked(api.getReview).mockResolvedValue(review({ session: session({ game: "pokemon" }) }));
    renderReview("/mtg/scan/s1/review");
    await vi.waitFor(() => expect(api.getSetup).toHaveBeenCalledWith("pokemon"));
    expect(api.getSetup).not.toHaveBeenCalledWith("mtg");
    expect(await screen.findByRole("link", { name: "Continue scanning" })).toHaveAttribute("href", "/pokemon/scan/s1");
  });


  it("saves into the collection of the game", async () => {
    vi.mocked(api.saveSession).mockResolvedValue({ saved: 2, redirect: "/pokemon/inventory", messages: [{ level: "success", text: "Saved 2 cards." }] });
    vi.mocked(api.getReview).mockResolvedValue(review({ session: session({ game: "pokemon" }) }));
    renderReview("/pokemon/scan/s1/review");
    await userEvent.click(await screen.findByRole("button", { name: "Save 2 cards" }));
    expect(await screen.findByText("collection page")).toBeInTheDocument();
    expect(api.getSetup).toHaveBeenCalledWith("pokemon");
    expect(screen.getByTestId("loc")).toHaveTextContent("/pokemon/inventory");
  });

  it("saving goes to the server's redirect and shows its messages there", async () => {
    vi.mocked(api.saveSession).mockResolvedValue({ saved: 2, redirect: "/pokemon/inventory", messages: [{ level: "success", text: "Saved 2 cards." }] });
    vi.mocked(api.getReview).mockResolvedValue(review({ session: session({ game: "pokemon" }) }));
    renderReview("/pokemon/scan/s1/review");
    await userEvent.click(await screen.findByRole("button", { name: "Save 2 cards" }));
    expect(await screen.findByText("collection page")).toBeInTheDocument();
    expect(screen.getByTestId("loc").textContent).toBe("/pokemon/inventory");
    expect(screen.getByText("Saved 2 cards.")).toHaveAttribute("data-variant", "success");
  });

  it("shows totals and merged lines", async () => {
    renderReview();
    expect(await screen.findByRole("heading", { name: "2 cards to save" })).toBeInTheDocument();
    expect(screen.getByText("1 unique · duplicates already merged")).toBeInTheDocument();
    expect(screen.getByText("Counterspell")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Save 2 cards" })).toBeEnabled();
    expect(screen.getByRole("link", { name: "Continue scanning" })).toHaveAttribute("href", "/mtg/scan/s1");
  });

  it("save disabled while cards need confirmation", async () => {
    vi.mocked(api.getReview).mockResolvedValue(review({ pending: [pendingLine], copies: 3 }));
    renderReview();
    expect(await screen.findByText("Confirm or remove 1 card to save.")).toBeInTheDocument();
    expect(screen.getByText(/saving is blocked until it is confirmed or removed/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Save 3 cards" })).toBeDisabled();
  });

  it("save disabled without cards", async () => {
    vi.mocked(api.getReview).mockResolvedValue(review({ lines: [], copies: 0, unique: 0 }));
    renderReview();
    expect(await screen.findByText("No cards scanned yet.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Save 0 cards" })).toBeDisabled();
  });

  it("shows no price, sale toggle or threshold: saving only adds to the collection", async () => {
    renderReview();
    expect(await screen.findByRole("button", { name: "Save 2 cards" })).toBeInTheDocument();
    expect(screen.queryByText(/€/)).not.toBeInTheDocument();
    expect(screen.queryByText("no price")).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /For sale|Collection only/ })).not.toBeInTheDocument();
    expect(screen.queryByLabelText(/List for sale/)).not.toBeInTheDocument();
  });

  it("stepper plus and minus", async () => {
    vi.mocked(api.updateLine).mockResolvedValue({ line: line({ quantity: 3 }), count: 3 });
    vi.mocked(api.undoLine).mockResolvedValue({ line: line({ quantity: 1 }), count: 1 });
    renderReview();
    await userEvent.click(await screen.findByRole("button", { name: "Add one copy of Counterspell" }));
    expect(api.updateLine).toHaveBeenCalledWith("l1", { quantity: 3 });
    await userEvent.click(screen.getByRole("button", { name: "Remove one copy of Counterspell" }));
    expect(api.undoLine).toHaveBeenCalledWith("l1");
  });

  it("edits condition, language and foil in the row", async () => {
    vi.mocked(api.updateLine).mockResolvedValue({ line: line(), count: 2 });
    renderReview();
    await chooseOption(await screen.findByRole("combobox", { name: "Condition of Counterspell" }), "EX");
    expect(api.updateLine).toHaveBeenCalledWith("l1", { condition: "EX" });
    await chooseOption(screen.getByRole("combobox", { name: "Language of Counterspell" }), "EN");
    expect(api.updateLine).toHaveBeenCalledWith("l1", { language: "EN" });
    await userEvent.click(screen.getByRole("button", { name: "Foil Counterspell" }));
    expect(api.updateLine).toHaveBeenCalledWith("l1", { foil: true });
    await userEvent.click(screen.getByRole("button", { name: "Remove Counterspell" }));
    expect(api.updateLine).toHaveBeenCalledWith("l1", { quantity: 0 });
  });

  it("changes the selected cards together", async () => {
    vi.mocked(api.getReview).mockResolvedValue(review({
      lines: [line({ quantity: 2 }), line({ uuid: "l2", printing: scanPrinting({ id: "x", name: "Brainstorm" }) })], copies: 3, unique: 2,
    }));
    vi.mocked(api.updateLine).mockResolvedValue({ line: line(), count: 3 });
    renderReview();
    expect(screen.queryByRole("toolbar", { name: "Selected cards" })).not.toBeInTheDocument();
    await userEvent.click(await screen.findByRole("checkbox", { name: "Select all" }));
    const bar = screen.getByRole("toolbar", { name: "Selected cards" });
    expect(bar).toHaveTextContent("2 selected");
    await chooseOption(within(bar).getByRole("combobox", { name: "Set condition" }), "Excellent");
    expect(api.updateLine).toHaveBeenCalledWith("l1", { condition: "EX" });
    expect(api.updateLine).toHaveBeenCalledWith("l2", { condition: "EX" });
    expect(screen.queryByRole("toolbar", { name: "Selected cards" })).not.toBeInTheDocument();

    await userEvent.click(screen.getByRole("checkbox", { name: "Select Brainstorm" }));
    await userEvent.click(within(screen.getByRole("toolbar", { name: "Selected cards" })).getByRole("button", { name: "Remove" }));
    expect(api.updateLine).toHaveBeenLastCalledWith("l2", { quantity: 0 });
  });

  it("filters by name and shows the cards to confirm or the foils", async () => {
    vi.mocked(api.getReview).mockResolvedValue(review({
      lines: [line(), line({ uuid: "l2", foil: true, printing: scanPrinting({ id: "x", name: "Brainstorm" }) })],
      pending: [pendingLine], copies: 3, unique: 2,
    }));
    renderReview();
    await userEvent.type(await screen.findByLabelText("Filter by name"), "brain");
    expect(screen.getByText("Brainstorm")).toBeInTheDocument();
    expect(screen.queryByText("Counterspell")).not.toBeInTheDocument();
    expect(screen.queryByText("Unconfirmed card")).not.toBeInTheDocument();
    await userEvent.clear(screen.getByLabelText("Filter by name"));
    await userEvent.click(screen.getByRole("button", { name: "To confirm 1" }));
    expect(screen.getByText("Unconfirmed card")).toBeInTheDocument();
    expect(screen.queryByText("Brainstorm")).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Foil 1" }));
    expect(screen.getByText("Brainstorm")).toBeInTheDocument();
    expect(screen.queryByText("Counterspell")).not.toBeInTheDocument();
  });

  it("confirm pending opens picker", async () => {
    vi.mocked(api.getReview).mockResolvedValue(review({ pending: [pendingLine] }));
    vi.mocked(api.confirmLine).mockResolvedValue({ line: line(), count: 3 });
    renderReview();
    await userEvent.click(await screen.findByRole("button", { name: "Confirm" }));
    expect(screen.getByRole("dialog", { name: "Which one is it?" })).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Confirm and continue" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(api.getReview).toHaveBeenCalledTimes(2);
  });

  it("remove pending sets quantity 0", async () => {
    vi.mocked(api.getReview).mockResolvedValue(review({ pending: [pendingLine] }));
    vi.mocked(api.updateLine).mockResolvedValue({ line: null, count: 2 });
    renderReview();
    await userEvent.click(await screen.findByRole("button", { name: "Remove unconfirmed card" }));
    expect(api.updateLine).toHaveBeenCalledWith("p1", { quantity: 0 });
  });

  it("save goes to the collection and shows the message there", async () => {
    vi.mocked(api.saveSession).mockResolvedValue({
      saved: 2, redirect: "/mtg/inventory", messages: [{ level: "success", text: "Saved 2 cards." }],
    });
    renderReview();
    await userEvent.click(await screen.findByRole("button", { name: "Save 2 cards" }));
    expect(api.saveSession).toHaveBeenCalledWith("s1");
    expect(await screen.findByText("collection page")).toBeInTheDocument();
    expect(screen.getByText("Saved 2 cards.")).toHaveAttribute("data-variant", "success");
  });

  it("save error is shown", async () => {
    vi.mocked(api.saveSession).mockRejectedValue(new ApiError("Some cards still need confirmation.", 409, "blocked"));
    renderReview();
    await userEvent.click(await screen.findByRole("button", { name: "Save 2 cards" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Some cards still need confirmation.");
  });

  it("Exit goes to the collection and leaves the session open", async () => {
    renderReview();
    await userEvent.click(await screen.findByRole("link", { name: "Exit" }));
    expect(await screen.findByText("collection page")).toBeInTheDocument();
    expect(screen.getByTestId("loc")).toHaveTextContent("/mtg/inventory");
    expect(screen.getByText("The scan session stays open: resume it from Scan cards.")).toBeInTheDocument();
    expect(api.discardSession).not.toHaveBeenCalled();
  });

  it("Discard session deletes it after confirming, then goes to the collection", async () => {
    vi.mocked(api.discardSession).mockResolvedValue(undefined);
    renderReview();
    await userEvent.click(await screen.findByRole("button", { name: "Discard session" }));
    const dialog = screen.getByRole("dialog", { name: "Discard this session?" });
    expect(dialog).toHaveTextContent("The 2 cards scanned in this session are deleted");
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(api.discardSession).not.toHaveBeenCalled();

    await userEvent.click(screen.getByRole("button", { name: "Discard session" }));
    await userEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Discard" }));
    expect(api.discardSession).toHaveBeenCalledWith("s1");
    expect(await screen.findByText("collection page")).toBeInTheDocument();
    expect(screen.getByText("Scan session discarded.")).toHaveAttribute("data-variant", "success");
  });

  it("a discard that fails stays on the review with the error", async () => {
    vi.mocked(api.discardSession).mockRejectedValue(new ApiError("Something went wrong (500) — try again", 500, "server"));
    renderReview();
    await userEvent.click(await screen.findByRole("button", { name: "Discard session" }));
    await userEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Discard" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Something went wrong (500)");
    expect(screen.queryByText("collection page")).not.toBeInTheDocument();
  });
});
