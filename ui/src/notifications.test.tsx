import { act, screen, waitFor, within } from "@testing-library/react";
import { useNavigate, useRouterState } from "@tanstack/react-router";
import { useNavigationCount } from "@/router/location";
import { Messages, useNotify, type Msg } from "./notifications";
import { renderWithRouter } from "./test/renderPage";

let go: (to: string) => void = () => {};
let notify: (msgs: Msg[], opts?: { afterNavigation?: boolean }) => void = () => {};

function Probe() {
  const nav = useNavigate();
  go = (to) => void nav({ href: to });
  notify = useNotify();
  return (
    <>
      <span data-testid="navigations" data-loaded={useRouterState({ select: (s) => Boolean(s.resolvedLocation) })}>
        {useNavigationCount()}
      </span>
      <Messages />
    </>
  );
}

/** Navigates, and waits for the page to be there (the router renders it after a microtask or two). */
async function navigate(to: string) {
  const before = Number(screen.getByTestId("navigations").textContent);
  act(() => go(to));
  await waitFor(() => expect(screen.getByTestId("navigations")).toHaveTextContent(String(before + 1)));
}

function renderProbe() {
  renderWithRouter(<Probe />, "/a");
}

/** Once the first page is there: before that, a navigation to the same URL only reloads it. */
async function renderLoaded() {
  renderProbe();
  await waitFor(() => expect(screen.getByTestId("navigations")).toHaveAttribute("data-loaded", "true"));
}

describe("notifications", () => {
  it("renders nothing without messages", () => {
    renderProbe();
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
  });

  it("renders each message with its level as class", () => {
    renderProbe();
    act(() => notify([{ level: "success", text: "Saved." }, { level: "warning", text: "Careful." }]));
    const list = screen.getByRole("status");
    expect(within(list).getByText("Saved.")).toHaveAttribute("data-variant", "success");
    expect(within(list).getByText("Careful.")).toHaveAttribute("data-variant", "warning");
  });

  it("a message shown on this page is cleared by the next navigation", async () => {
    renderProbe();
    act(() => notify([{ level: "success", text: "Published." }]));
    expect(screen.getByText("Published.")).toBeInTheDocument();
    await navigate("/b");
    expect(screen.queryByText("Published.")).not.toBeInTheDocument();
  });

  it("a message before a redirect shows on the next page, then clears", async () => {
    renderProbe();
    act(() => notify([{ level: "success", text: "Added 4× Lightning Bolt." }], { afterNavigation: true }));
    await navigate("/b");
    expect(screen.getByText("Added 4× Lightning Bolt.")).toBeInTheDocument();
    await navigate("/c");
    expect(screen.queryByText("Added 4× Lightning Bolt.")).not.toBeInTheDocument();
  });

  it("a navigation to the URL already shown clears the messages too", async () => {
    await renderLoaded();
    act(() => notify([{ level: "success", text: "Published." }]));
    await navigate("/a");
    expect(screen.queryByText("Published.")).not.toBeInTheDocument();
  });

  it("a message before a redirect to the URL already shown shows there, then clears", async () => {
    await renderLoaded();
    act(() => notify([{ level: "success", text: "Saved." }], { afterNavigation: true }));
    await navigate("/a");
    expect(screen.getByText("Saved.")).toBeInTheDocument();
    await navigate("/b");
    expect(screen.queryByText("Saved.")).not.toBeInTheDocument();
  });

  it("a new action's messages replace the ones already shown, as a new Django request consumed them", () => {
    renderProbe();
    act(() => notify([{ level: "success", text: "Listing saved." }]));
    act(() => notify([{ level: "error", text: "Publish failed: down" }, { level: "warning", text: "Bolt: x" }]));
    expect(screen.getAllByRole("listitem").map((li) => li.textContent)).toEqual(["Publish failed: down", "Bolt: x"]);
  });
});
