import { act, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useLocation } from "@tanstack/react-router";
import { renderPage, renderWithRoutes } from "../test/renderPage";
import { ApiError } from "../api/client";
import * as api from "../api/scan";
import { useAutoscan } from "../autoscan/useAutoscan";
import { toJpeg } from "../camera/crop";
import { useCamera } from "../camera/useCamera";
import { candidate, line, session, setup } from "../test/fixtures";
import { chooseOption } from "../test/select";
import CameraScreen from "./CameraScreen";

vi.mock("../api/scan");
vi.mock("../camera/useCamera");
vi.mock("../camera/crop");
vi.mock("../autoscan/useAutoscan");

type AutoscanOptions = Parameters<typeof useAutoscan>[0];
let autoscan: AutoscanOptions;
const done = vi.fn();
const retake = vi.fn();

beforeEach(() => {
  done.mockReset();
  retake.mockReset();
  vi.mocked(useCamera).mockReturnValue(camera());
  vi.mocked(toJpeg).mockResolvedValue(new Blob(["jpeg"]));
  vi.mocked(useAutoscan).mockImplementation((opts) => {
    autoscan = opts;
    return { phase: "armed", metrics: null, manual: () => opts.onCapture(), done, retake };
  });
  vi.mocked(api.getSetup).mockResolvedValue(setup());
  vi.mocked(api.getSession).mockResolvedValue({ session: session() });
  vi.mocked(api.getReview).mockResolvedValue({ session: session(), lines: [], pending: [], copies: 0, unique: 0 });
});

function camera(over: Partial<ReturnType<typeof useCamera>> = {}): ReturnType<typeof useCamera> {
  return { videoRef: { current: null }, ready: true, error: null, devices: [{ id: "c1", label: "Webcam" }], current: "c1", select: vi.fn(), ...over };
}

function Loc() {
  return <span data-testid="loc">{useLocation().pathname}</span>;
}

function Href() {
  return <span data-testid="href">{useLocation().href}</span>;
}

function renderCamera(path = "/mtg/scan/s1/") {
  return renderWithRoutes({
    "/$game/scan/$uuid/": <><CameraScreen /><Loc /></>,
    "/$game/scan/$uuid/review": <p>review page</p>,
    "/$game/inventory": <><p>collection page</p><Loc /></>,
  }, path);
}

const added = (over = {}) => ({ result: "added" as const, message: "Added · 1 copy", line: line(), count: 1, ...over });

describe("CameraScreen", () => {
  it("leaves a saved session for its game's collection, replacing the page", async () => {
    vi.mocked(api.getSession).mockResolvedValue({ session: session({ status: "saved", game: "pokemon" }) });
    renderCamera("/mtg/scan/s1");
    expect(await screen.findByText("collection page")).toBeInTheDocument();
    expect(screen.getByTestId("loc")).toHaveTextContent("/pokemon/inventory");
    expect(api.getSetup).not.toHaveBeenCalled();
  });


  it("goes to the game of the session", async () => {
    vi.mocked(api.getSession).mockResolvedValue({ session: session({ game: "pokemon" }) });
    renderCamera("/mtg/scan/s1");
    await vi.waitFor(() => expect(screen.getByTestId("loc")).toHaveTextContent("/pokemon/scan/s1"));
    expect(api.getSetup).toHaveBeenCalledWith("pokemon");
  });

  it("asks the setup of the game of the URL", async () => {
    vi.mocked(api.getSession).mockResolvedValue({ session: session({ game: "lorcana" }) });
    renderCamera("/lorcana/scan/s1");
    await vi.waitFor(() => expect(api.getSetup).toHaveBeenCalledWith("lorcana"));
  });

  it("starts the webcam at once, with no phone hand-off", async () => {
    vi.mocked(api.getSession).mockResolvedValue({ session: session({ count: 4 }) });
    renderCamera();
    expect(await screen.findByRole("link", { name: "Close and review" })).toBeInTheDocument();
    expect(useCamera).toHaveBeenCalled();
    expect(screen.queryByRole("heading", { name: "Prefer your phone?" })).not.toBeInTheDocument();
    expect(screen.queryByRole("img", { name: /QR code/ })).not.toBeInTheDocument();
    expect(screen.queryByText(/not HTTPS/)).not.toBeInTheDocument();
    expect(screen.getByTestId("count")).toHaveTextContent("4");
  });

  it("chooses among the cameras when there are several", async () => {
    const select = vi.fn();
    vi.mocked(useCamera).mockReturnValue(camera({ devices: [{ id: "c1", label: "Built-in" }, { id: "c2", label: "Logitech BRIO" }], select }));
    renderCamera();
    const trigger = await screen.findByRole("combobox", { name: "Camera" });
    expect(trigger).toHaveTextContent("Built-in");
    await chooseOption(trigger, "Logitech BRIO");
    expect(select).toHaveBeenCalledWith("c2");
  });

  it("no camera choice with a single camera", async () => {
    renderCamera();
    await screen.findByRole("link", { name: "Close and review" });
    expect(screen.queryByRole("combobox", { name: "Camera" })).not.toBeInTheDocument();
  });

  it("saved session goes to collection", async () => {
    vi.mocked(api.getSession).mockResolvedValue({ session: session({ status: "saved" }) });
    renderCamera();
    expect(await screen.findByText("collection page")).toBeInTheDocument();
  });

  it("a shot adds the card and updates count", async () => {
    vi.mocked(api.capture).mockResolvedValue(added({ count: 5 }));
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    await act(() => autoscan.onCapture());
    expect(api.capture).toHaveBeenCalledWith("s1", expect.any(Blob), expect.any(String));
    expect(await screen.findByText("Added · 1 copy")).toBeInTheDocument();
    expect(screen.getByText("Counterspell")).toBeInTheDocument();
    expect(screen.getByText("DMR 45 · NM · IT")).toBeInTheDocument();
    expect(screen.getByTestId("count")).toHaveTextContent("5");
    expect(done).toHaveBeenCalledWith(false);
  });

  it("only one capture at a time", async () => {
    let resolve!: (v: ReturnType<typeof added>) => void;
    vi.mocked(api.capture).mockReturnValue(new Promise((r) => (resolve = r)));
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    act(() => void autoscan.onCapture());
    act(() => void autoscan.onCapture());
    await act(async () => resolve(added()));
    expect(api.capture).toHaveBeenCalledTimes(1);
  });

  it("uncertain capture opens the confirm panel and pauses autoscan", async () => {
    const pending = line({ uuid: "p1", printing: null, needs_confirmation: true, candidates: [candidate()] });
    vi.mocked(api.capture).mockResolvedValue({ result: "confirm", message: "Which one is it?", line: pending, count: 1 });
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    await act(() => autoscan.onCapture());
    expect(await screen.findByRole("dialog", { name: "Which one is it?" })).toBeInTheDocument();
    expect(autoscan.paused).toBe(true);
    await userEvent.click(screen.getByRole("button", { name: "Decide later" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(autoscan.paused).toBe(false);
  });

  it("Retake photo discards the uncertain line and shoots the same card again", async () => {
    const pending = line({ uuid: "p1", printing: null, needs_confirmation: true, candidates: [candidate()] });
    vi.mocked(api.capture).mockResolvedValue({ result: "confirm", message: "Which one is it?", line: pending, count: 1 });
    vi.mocked(api.undoLine).mockResolvedValue({ line: null, count: 0 });
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    await act(() => autoscan.onCapture());
    await userEvent.click(await screen.findByRole("button", { name: "Retake photo" }));
    expect(api.undoLine).toHaveBeenCalledWith("p1");
    expect(retake).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(autoscan.paused).toBe(false);
    expect(screen.getByTestId("count")).toHaveTextContent("0");
  });

  it("Search by hand has no Retake photo", async () => {
    renderCamera();
    await userEvent.click(await screen.findByRole("button", { name: "Search by name" }));
    expect(await screen.findByRole("dialog", { name: "Search a card" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Retake photo" })).not.toBeInTheDocument();
  });

  it("confirming shows the card as added", async () => {
    const pending = line({ uuid: "p1", printing: null, needs_confirmation: true, candidates: [candidate()] });
    vi.mocked(api.capture).mockResolvedValue({ result: "confirm", message: "Which one is it?", line: pending, count: 1 });
    vi.mocked(api.confirmLine).mockResolvedValue({ line: line(), count: 1 });
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    await act(() => autoscan.onCapture());
    await userEvent.click(await screen.findByRole("button", { name: "Confirm and continue" }));
    expect(await screen.findByText("Counterspell")).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("foil toggles last card", async () => {
    vi.mocked(api.capture).mockResolvedValue(added());
    vi.mocked(api.updateLine).mockResolvedValue({ line: line({ foil: true }), count: 1 });
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    await act(() => autoscan.onCapture());
    await userEvent.click(await screen.findByRole("button", { name: "Foil" }));
    expect(api.updateLine).toHaveBeenCalledWith("l1", { foil: true });
    expect(await screen.findByRole("button", { name: "Foil" })).toHaveAttribute("aria-pressed", "true");
  });

  it("undo removes last card", async () => {
    vi.mocked(api.capture).mockResolvedValue(added());
    vi.mocked(api.undoLine).mockResolvedValue({ line: null, count: 0 });
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    await act(() => autoscan.onCapture());
    await userEvent.click(await screen.findByRole("button", { name: "Undo" }));
    expect(api.undoLine).toHaveBeenCalledWith("l1");
    expect(await screen.findByText("Removed")).toBeInTheDocument();
    expect(screen.queryByText("Counterspell")).not.toBeInTheDocument();
    expect(screen.getByTestId("count")).toHaveTextContent("0");
  });

  it("no card shows the message", async () => {
    vi.mocked(api.capture).mockResolvedValue({ result: "no_card", message: "No card in the picture — frame a card", line: null, count: 0 });
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    await act(() => autoscan.onCapture());
    expect(await screen.findByText("No card in the picture — frame a card")).toBeInTheDocument();
    expect(done).toHaveBeenCalledWith(true);
  });

  it("error shows message and help link", async () => {
    vi.mocked(api.capture).mockRejectedValue(
      new ApiError("The card catalog is empty", 503, "service_missing", "/help/catalog/"),
    );
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    await act(() => autoscan.onCapture());
    expect(await screen.findByText("The card catalog is empty")).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "See how to fix it" })).toHaveAttribute("href", "/help/catalog/");
    expect(done).toHaveBeenCalled();
  });

  it("network error offers retry with the same photo and id", async () => {
    vi.mocked(api.isNetworkError).mockReturnValue(true);
    vi.mocked(api.capture).mockRejectedValueOnce(new TypeError("Failed to fetch")).mockResolvedValueOnce(added());
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    await act(() => autoscan.onCapture());
    expect(await screen.findByText("No connection — retry to send the same photo")).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByText("Added · 1 copy")).toBeInTheDocument();
    const [first, second] = vi.mocked(api.capture).mock.calls;
    expect(second[1]).toBe(first[1]);
    expect(second[2]).toBe(first[2]);
  });

  it("the next shot after a failed upload resends it instead of a new photo", async () => {
    vi.mocked(api.isNetworkError).mockReturnValue(true);
    vi.mocked(api.capture).mockRejectedValueOnce(new TypeError("Failed to fetch")).mockResolvedValueOnce(added());
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    await act(() => autoscan.onCapture());
    await screen.findByText(/No connection/);
    await act(() => autoscan.onCapture());
    const [first, second] = vi.mocked(api.capture).mock.calls;
    expect(second[2]).toBe(first[2]);
    expect(toJpeg).toHaveBeenCalledTimes(1);
  });

  it("retried_capture_shows_a_single_line", async () => {
    vi.mocked(api.isNetworkError).mockReturnValue(true);
    // the answer to the first upload was lost; the retry carries the same capture id and the server answers "handled"
    vi.mocked(api.capture)
      .mockRejectedValueOnce(new TypeError("Failed to fetch"))
      .mockResolvedValueOnce({ result: "handled", message: "Added · 1 copy", line: line(), count: 1 });
    vi.mocked(api.getReview).mockResolvedValue({ session: session(), lines: [line()], pending: [], copies: 1, unique: 1 });
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    await act(() => autoscan.onCapture());
    await userEvent.click(await screen.findByRole("button", { name: "Retry" }));
    expect(await screen.findByText("Added · 1 copy")).toBeInTheDocument();
    const [first, second] = vi.mocked(api.capture).mock.calls;
    expect(second[2]).toBe(first[2]);
    const list = await screen.findByRole("region", { name: "This session" });
    expect(list).toHaveTextContent("1 card · 1 unique");
    expect(within(list).getAllByText("Counterspell")).toHaveLength(1);
  });

  it("other errors show their own message", async () => {
    vi.mocked(api.isNetworkError).mockReturnValue(false);
    vi.mocked(toJpeg).mockRejectedValue(new Error("Could not take the photo"));
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    await act(() => autoscan.onCapture());
    expect(await screen.findByText("Could not take the photo")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Retry" })).not.toBeInTheDocument();
  });


  it("reopened session shows the last added card", async () => {
    vi.mocked(api.getSession).mockResolvedValue({ session: session({ count: 2, last_line: line({ quantity: 2 }) }) });
    renderCamera();
    expect(await screen.findByText("Last added")).toBeInTheDocument();
    expect(screen.getByText("Counterspell")).toBeInTheDocument();
  });

  it("there is no manual shutter", async () => {
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    expect(screen.queryByRole("button", { name: "Take photo" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Auto" })).not.toBeInTheDocument();
  });

  it("camera error is shown", async () => {
    vi.mocked(useCamera).mockReturnValue(camera({
      ready: false, error: "Camera not available (HTTPS and permission are required). Use Search.", devices: [], current: null,
    }));
    renderCamera();
    expect(await screen.findByText(/Camera not available/)).toBeInTheDocument();
  });

  it("search is disabled while a photo is being recognised", async () => {
    vi.mocked(api.capture).mockReturnValue(new Promise(() => {}));
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    act(() => void autoscan.onCapture());
    expect(screen.getByRole("button", { name: "Search by name" })).toBeDisabled();
  });

  it("a confirm arriving over the search panel opens a fresh confirm panel", async () => {
    let resolve!: (v: Awaited<ReturnType<typeof api.capture>>) => void;
    vi.mocked(api.capture).mockReturnValue(new Promise((r) => (resolve = r)));
    vi.mocked(api.search).mockResolvedValue({ results: [], where: "dmr", warnings: [] });
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    await userEvent.click(screen.getByRole("button", { name: "Search by name" }));
    await userEvent.type(screen.getByLabelText("Search by name"), "sheol");
    act(() => void autoscan.onCapture());
    const pending = line({ uuid: "p1", printing: null, language: "IT", condition: "EX", needs_confirmation: true, candidates: [candidate()] });
    await act(async () => resolve({ result: "confirm", message: "Which one is it?", line: pending, count: 1 }));
    expect(await screen.findByRole("dialog", { name: "Which one is it?" })).toBeInTheDocument();
    expect(screen.getByLabelText("Search by name")).toHaveValue("");
    expect(screen.getAllByRole("radio")[0]).toBeChecked();
    expect(screen.getByLabelText("Language")).toHaveTextContent("Italian");
    expect(screen.getByLabelText("Condition")).toHaveTextContent("Excellent");
  });

  it("search opens the add panel", async () => {
    renderCamera();
    await userEvent.click(await screen.findByRole("button", { name: "Search by name" }));
    expect(screen.getByRole("dialog", { name: "Search a card" })).toBeInTheDocument();
    expect(autoscan.paused).toBe(true);
  });

  it("keyboard: F foils and Backspace undoes the last card, / opens the search, P pauses the autoscan", async () => {
    vi.mocked(api.capture).mockResolvedValue(added());
    vi.mocked(api.updateLine).mockResolvedValue({ line: line({ foil: true }), count: 1 });
    vi.mocked(api.undoLine).mockResolvedValue({ line: null, count: 0 });
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    await act(() => autoscan.onCapture());
    await userEvent.keyboard("f");
    expect(api.updateLine).toHaveBeenCalledWith("l1", { foil: true });
    await userEvent.keyboard("{Backspace}");
    expect(api.undoLine).toHaveBeenCalledWith("l1");
    await userEvent.keyboard("p");
    expect(autoscan.paused).toBe(true);
    expect(screen.getByText("Autoscan paused — press P to resume")).toBeInTheDocument();
    await userEvent.keyboard("p");
    expect(autoscan.paused).toBe(false);
    await userEvent.keyboard("/");
    expect(screen.getByRole("dialog", { name: "Search a card" })).toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("lists the session's cards beside the camera; one to confirm opens the panel", async () => {
    const pending = line({ uuid: "p1", printing: null, needs_confirmation: true, candidates: [candidate()] });
    vi.mocked(api.getReview).mockResolvedValue({
      session: session(), lines: [line({ quantity: 3 })], pending: [pending], copies: 4, unique: 1,
    });
    renderCamera();
    const list = await screen.findByRole("region", { name: "This session" });
    expect(list).toHaveTextContent("4 cards · 1 unique");
    expect(within(list).getByText("Counterspell")).toBeInTheDocument();
    expect(within(list).getByLabelText("3 copies")).toBeInTheDocument();
    await userEvent.click(within(list).getByRole("button", { name: "Confirm" }));
    expect(screen.getByRole("dialog", { name: "Which one is it?" })).toBeInTheDocument();
    expect(autoscan.paused).toBe(true);
  });

  it("Discard removes the uncertain line and goes on scanning", async () => {
    const pending = line({ uuid: "p1", printing: null, needs_confirmation: true, candidates: [candidate()] });
    vi.mocked(api.capture).mockResolvedValue({ result: "confirm", message: "Which one is it?", line: pending, count: 1 });
    vi.mocked(api.updateLine).mockResolvedValue({ line: null, count: 0 });
    renderCamera();
    await screen.findByRole("button", { name: "Search by name" });
    await act(() => autoscan.onCapture());
    await userEvent.click(await screen.findByRole("button", { name: "Discard" }));
    expect(api.updateLine).toHaveBeenCalledWith("p1", { quantity: 0 });
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(autoscan.paused).toBe(false);
    expect(screen.getByTestId("count")).toHaveTextContent("0");
  });

  it("debug overlay with ?debug=1", async () => {
    vi.mocked(useAutoscan).mockImplementation((opts) => {
      autoscan = opts;
      return {
        phase: "steadying", manual: vi.fn(), done, retake,
        metrics: { edges: 0.12, sharpness: 3.4, motion: 1.5, present: true, sharp: true, still: true, change: 31.5, fromBackground: Infinity,
          sharpRange: [2.9, 3.6], motionRange: [0.8, 2.1] },
      };
    });
    renderCamera("/mtg/scan/s1/?debug=1");
    expect(await screen.findByTestId("debug")).toHaveTextContent("steadying");
    expect(screen.getByTestId("debug")).toHaveTextContent("edges 0.120");
    expect(screen.getByTestId("debug")).toHaveTextContent("change 31.5 bg Infinity");
    expect(screen.getByTestId("debug")).toHaveTextContent("sharp 3.40 ok (2.90–3.60)");
    expect(autoscan.debug).toBe(true);
  });

  it("on the real route, only ?debug=1 is kept: another value and unknown params are dropped from the URL", async () => {
    vi.mocked(useAutoscan).mockImplementation((opts) => {
      autoscan = opts;
      return { phase: "steadying", manual: vi.fn(), done, retake, metrics: { edges: 0.12, sharpness: 3.4, motion: 1.5, present: true, sharp: true, still: true, change: 1, fromBackground: 1, sharpRange: [2.9, 3.6], motionRange: [0.8, 2.1] } };
    });
    renderPage("/mtg/scan/s1?debug=2&x=1", <Href />);
    await vi.waitFor(() => expect(api.getSetup).toHaveBeenCalledWith("mtg"));
    expect(await screen.findByRole("link", { name: "Close and review" })).toBeInTheDocument();
    expect(screen.queryByTestId("debug")).not.toBeInTheDocument();
    expect(autoscan.debug).toBe(false);
    await vi.waitFor(() => expect(screen.getByTestId("href").textContent).toBe("/mtg/scan/s1"));
  });

  it("on the real route, ?debug=1 shows the metrics and stays through the game redirect", async () => {
    vi.mocked(api.getSession).mockResolvedValue({ session: session({ game: "pokemon" }) });
    vi.mocked(useAutoscan).mockImplementation((opts) => {
      autoscan = opts;
      return { phase: "steadying", manual: vi.fn(), done, retake, metrics: { edges: 0.12, sharpness: 3.4, motion: 1.5, present: true, sharp: true, still: true, change: 1, fromBackground: 1, sharpRange: [2.9, 3.6], motionRange: [0.8, 2.1] } };
    });
    renderPage("/mtg/scan/s1?debug=1", <Href />);
    await vi.waitFor(() => expect(screen.getByTestId("href").textContent).toBe("/pokemon/scan/s1?debug=1"));
    expect(await screen.findByTestId("debug")).toHaveTextContent("steadying");
    expect(autoscan.debug).toBe(true);
  });
});
