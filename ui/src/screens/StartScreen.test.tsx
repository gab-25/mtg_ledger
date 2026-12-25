import { chooseOption } from "@/test/select";
import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useLocation } from "@tanstack/react-router";
import { renderWithRoutes } from "../test/renderPage";
import * as api from "../api/scan";
import { ApiError } from "../api/client";
import type { OpenSession } from "../api/types";
import { DMR, session, setup } from "../test/fixtures";
import StartScreen from "./StartScreen";

vi.mock("../api/scan");

beforeEach(() => {
  vi.mocked(api.listSessions).mockResolvedValue({ results: [] });
});

const openSession = (over: Partial<OpenSession> = {}): OpenSession => ({
  ...session(), created_at: "2026-11-11T08:00:00Z", updated_at: "2026-11-11T09:00:00Z", ...over,
});

function Loc() {
  return <span data-testid="loc">{useLocation().pathname}</span>;
}

function renderStart(path = "/mtg/scan") {
  return renderWithRoutes({
    "/$game/scan": <StartScreen />,
    "/$game/scan/$uuid": <><p>camera page</p><Loc /></>,
  }, path);
}

describe("StartScreen", () => {
  it("preselects last expansion and condition", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(setup({ defaults: { expansion_id: DMR.id, condition: "EX", language: "EN" } }));
    renderStart();
    expect(await screen.findByLabelText("Expansion")).toHaveTextContent("DMR · Dominaria Remastered");
    expect(screen.getByRole("radio", { name: "EX" })).toBeChecked();
    expect(screen.getByRole("link", { name: "Collection" })).toHaveAttribute("href", "/mtg/inventory");
  });

  it("starts the session with the chosen language", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(setup());
    vi.mocked(api.startSession).mockResolvedValue({ session: session({ uuid: "abc" }), warnings: [] });
    renderStart();
    await userEvent.click(await screen.findByRole("radio", { name: "Italian" }));
    await userEvent.click(screen.getByRole("button", { name: "Start scanning" }));
    expect(api.startSession).toHaveBeenCalledWith("mtg", null, "NM", "IT", "");
  });

  it("preselects the language of the last session", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(setup({ defaults: { expansion_id: null, condition: "NM", language: "IT" } }));
    renderStart();
    expect(await screen.findByRole("radio", { name: "Italian" })).toBeChecked();
    expect(screen.getByRole("radio", { name: "English" })).not.toBeChecked();
  });

  it("falls back to EN when the server sends no language", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(setup({ defaults: { expansion_id: null, condition: "NM" } }));
    vi.mocked(api.startSession).mockResolvedValue({ session: session({ uuid: "abc" }), warnings: [] });
    renderStart();
    expect(await screen.findByRole("radio", { name: "English" })).toBeChecked();
    await userEvent.click(screen.getByRole("button", { name: "Start scanning" }));
    expect(api.startSession).toHaveBeenCalledWith("mtg", null, "NM", "EN", "");
  });

  it("shows the language in the open sessions list", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(setup());
    vi.mocked(api.listSessions).mockResolvedValue({ results: [openSession({ default_language: "IT" })] });
    renderStart();
    expect(await screen.findByText(/· NM · IT/)).toBeInTheDocument();
  });

  it("shows missing-service warnings with links", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(
      setup({ missing: [{ message: "The card catalog is empty: update the catalog first.", url: "/help/catalog/" }] }),
    );
    renderStart();
    expect(await screen.findByText(/The card catalog is empty/)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "See how to set it up" })).toHaveAttribute("href", "/help/catalog/");
  });

  it("explains_recognition_is_not_available_until_the_catalog_update_builds_it", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(
      setup({
        missing: [{
          message: 'Card recognition is not available until the catalog update builds it: run "Update catalog". You can still add cards by name.',
          url: "",
        }],
      }),
    );
    renderStart();
    expect(await screen.findByText(/not available until the catalog update builds it/)).toBeInTheDocument();
    expect(screen.queryByRole("link", { name: "See how to set it up" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /Start scanning/ })).toBeEnabled();
  });

  it("starts session and navigates to camera", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(setup());
    vi.mocked(api.startSession).mockResolvedValue({ session: session({ uuid: "abc" }), warnings: [] });
    renderStart();
    await chooseOption(await screen.findByLabelText("Expansion"), "DMR · Dominaria Remastered");
    await userEvent.click(screen.getByRole("radio", { name: "EX" }));
    await userEvent.click(screen.getByRole("button", { name: "Start scanning" }));
    expect(api.startSession).toHaveBeenCalledWith("mtg", DMR.id, "EX", "EN", "");
    expect(await screen.findByText("camera page")).toBeInTheDocument();
  });

  it("All expansions sends null", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(setup({ defaults: { expansion_id: DMR.id, condition: "NM" } }));
    vi.mocked(api.startSession).mockResolvedValue({ session: session(), warnings: [] });
    renderStart();
    await chooseOption(await screen.findByLabelText("Expansion"), "All expansions");
    await userEvent.click(screen.getByRole("button", { name: "Start scanning" }));
    expect(api.startSession).toHaveBeenCalledWith("mtg", null, "NM", "EN", "");
  });

  it("sends the purchase lot typed with the session", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(setup());
    vi.mocked(api.startSession).mockResolvedValue({ session: session({ uuid: "abc" }), warnings: [] });
    renderStart();
    await userEvent.type(await screen.findByLabelText("Purchase lot"), " PL-0415 ");
    await userEvent.click(screen.getByRole("button", { name: "Start scanning" }));
    expect(api.startSession).toHaveBeenCalledWith("mtg", null, "NM", "EN", "PL-0415");
    expect(await screen.findByText("camera page")).toBeInTheDocument();
  });

  it("shows warnings from start and still opens the camera", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(setup({ warnings: ["Could not load the expansions from CardTrader: down"] }));
    vi.mocked(api.startSession).mockResolvedValue({ session: session({ uuid: "abc" }), warnings: ["Could not preload DMR"] });
    renderStart();
    expect(await screen.findByText(/Could not load the expansions/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Start scanning" }));
    expect(await screen.findByText("camera page")).toBeInTheDocument();
  });

  it("starts scanning here, on any device", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(setup());
    vi.spyOn(navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (iPhone; CPU iPhone OS 18_0) Mobile/15E148");
    renderStart();
    expect(await screen.findByRole("button", { name: "Start scanning" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Open camera" })).not.toBeInTheDocument();
    expect(screen.queryByText(/switch to your phone/)).not.toBeInTheDocument();
  });

  it("shows a load error", async () => {
    vi.mocked(api.getSetup).mockRejectedValue(new Error("Something went wrong (500) — try again"));
    renderStart();
    expect(await screen.findByRole("alert")).toHaveTextContent("Something went wrong (500)");
  });

  it("offers the open sessions to resume, above a new one", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(setup());
    vi.mocked(api.listSessions).mockResolvedValue({
      results: [openSession({ uuid: "s1", count: 12 }), openSession({ uuid: "s2", expansion: null, default_condition: "EX", count: 1 })],
    });
    renderStart();
    const list = await screen.findByRole("region", { name: "Open sessions" });
    const [first, second] = within(list).getAllByRole("listitem");
    expect(first).toHaveTextContent("DMR · Dominaria Remastered · NM");
    expect(first).toHaveTextContent("12 cards · started");
    expect(within(first).getByRole("link", { name: "Resume DMR · Dominaria Remastered · NM" })).toHaveAttribute("href", "/mtg/scan/s1");
    expect(within(first).getByRole("link", { name: /Resume/ })).toHaveAttribute("data-variant", "primary");
    expect(second).toHaveTextContent("All expansions · EX");
    expect(second).toHaveTextContent("1 card · started");
    expect(within(second).getByRole("link", { name: /Resume/ })).toHaveAttribute("data-variant", "raised");
    expect(screen.getByRole("button", { name: "Start scanning" })).toHaveAttribute("data-variant", "raised");
  });

  it("without open sessions, or if they can't be listed, only the new session form", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(setup());
    vi.mocked(api.listSessions).mockRejectedValue(new ApiError("Something went wrong (500) — try again", 500, "server"));
    renderStart();
    const button = await screen.findByRole("button", { name: "Start scanning" });
    expect(button).toHaveAttribute("data-variant", "primary");
    expect(screen.queryByRole("region", { name: "Open sessions" })).not.toBeInTheDocument();
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("discards an open session after confirming, cancel keeps it", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(setup());
    vi.mocked(api.listSessions).mockResolvedValue({ results: [openSession({ uuid: "s1", count: 12 })] });
    vi.mocked(api.discardSession).mockResolvedValue(undefined);
    renderStart();
    const list = await screen.findByRole("region", { name: "Open sessions" });
    await userEvent.click(within(list).getByRole("button", { name: "Discard DMR · Dominaria Remastered · NM" }));
    expect(within(list).getByText("Discard this session and its 12 cards?")).toBeInTheDocument();
    await userEvent.click(within(list).getByRole("button", { name: "Cancel" }));
    expect(api.discardSession).not.toHaveBeenCalled();
    expect(within(list).getByRole("link", { name: /Resume/ })).toBeInTheDocument();

    await userEvent.click(within(list).getByRole("button", { name: /Discard DMR/ }));
    await userEvent.click(within(list).getByRole("button", { name: "Discard" }));
    expect(api.discardSession).toHaveBeenCalledWith("s1");
    await vi.waitFor(() => expect(screen.queryByRole("region", { name: "Open sessions" })).not.toBeInTheDocument());
    expect(screen.getByRole("button", { name: "Start scanning" })).toHaveAttribute("data-variant", "primary");
  });

  it("a session already discarded elsewhere just leaves the list; other errors are shown", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(setup());
    vi.mocked(api.listSessions).mockResolvedValue({ results: [openSession({ uuid: "s1" }), openSession({ uuid: "s2" })] });
    vi.mocked(api.discardSession)
      .mockRejectedValueOnce(new ApiError("Not found.", 404, "not_found"))
      .mockRejectedValueOnce(new ApiError("Something went wrong (500) — try again", 500, "server"));
    renderStart();
    const list = await screen.findByRole("region", { name: "Open sessions" });
    const discard = async (row: HTMLElement) => {
      await userEvent.click(within(row).getByRole("button", { name: /Discard DMR/ }));
      await userEvent.click(within(row).getByRole("button", { name: "Discard" }));
    };
    await discard(within(list).getAllByRole("listitem")[0]);
    await vi.waitFor(() => expect(within(list).getAllByRole("listitem")).toHaveLength(1));
    await discard(within(list).getAllByRole("listitem")[0]);
    expect(await screen.findByRole("alert")).toHaveTextContent("Something went wrong (500)");
    expect(within(list).getAllByRole("listitem")).toHaveLength(1);
  });

  it("works in the game of the URL", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(setup());
    vi.mocked(api.startSession).mockResolvedValue({ session: session({ uuid: "abc", game: "pokemon" }), warnings: [] });
    renderStart("/pokemon/scan");
    await screen.findByLabelText("Expansion");
    expect(api.getSetup).toHaveBeenCalledWith("pokemon");
    expect(api.listSessions).toHaveBeenCalledWith("pokemon");
    await userEvent.click(screen.getByRole("button", { name: "Start scanning" }));
    expect(api.startSession).toHaveBeenCalledWith("pokemon", null, "NM", "EN", "");
    expect(await screen.findByText("camera page")).toBeInTheDocument();
    expect(screen.getByTestId("loc")).toHaveTextContent("/pokemon/scan/abc");
  });

  it("previews the webcam to scan with, and remembers the one chosen", async () => {
    vi.mocked(api.getSetup).mockResolvedValue(setup());
    const stop = vi.fn();
    const stream = { getTracks: () => [{ stop }], getVideoTracks: () => [{ getSettings: () => ({ deviceId: "c1" }) }] };
    const getUserMedia = vi.fn().mockResolvedValue(stream);
    const enumerateDevices = vi.fn().mockResolvedValue([
      { kind: "videoinput", deviceId: "c1", label: "Built-in" },
      { kind: "videoinput", deviceId: "c2", label: "Logitech BRIO" },
      { kind: "audioinput", deviceId: "m1", label: "Mic" },
    ]);
    Object.defineProperty(navigator, "mediaDevices", { value: { getUserMedia, enumerateDevices }, configurable: true });
    try {
      renderStart();
      const camera = await screen.findByLabelText("Camera");
      await vi.waitFor(() => expect(camera).toHaveTextContent("Built-in"));
      await chooseOption(camera, "Logitech BRIO");
      expect(localStorage.getItem("scanCamera")).toBe("c2");
      await vi.waitFor(() => expect(getUserMedia).toHaveBeenLastCalledWith(
        expect.objectContaining({ video: expect.objectContaining({ deviceId: { exact: "c2" } }) }),
      ));
    } finally {
      Object.defineProperty(navigator, "mediaDevices", { value: undefined, configurable: true });
      localStorage.removeItem("scanCamera");
    }
  });
});
