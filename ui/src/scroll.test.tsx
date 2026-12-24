import { act, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { HrefLink } from "@/router/HrefLink";
import { useShownUrl } from "@/test/location";
import { useAction } from "./actions";
import ScrollToTop from "./ScrollToTop";
import { renderWithRouter } from "./test/renderPage";

function Page() {
  const action = useAction(() => Promise.resolve({ messages: [{ level: "success", text: "Done." }] }));
  const inDialog = useAction(() => Promise.resolve({ messages: [{ level: "success", text: "Saved." }] }), { navigates: true });
  const failing = useAction(() => Promise.reject(new Error("Down.")), { navigates: true });
  return (
    <>
      <HrefLink href="/a?edit=7">open dialog</HrefLink>
      <button onClick={() => inDialog.mutate()}>save in dialog</button>
      <button onClick={() => failing.mutate()}>fail in dialog</button>
      <HrefLink href="/b">to b</HrefLink>
      <HrefLink href="/c#part">to c</HrefLink>
      <button onClick={() => action.mutate()}>act</button>
    </>
  );
}

function Pages() {
  const { pathname } = useShownUrl();
  if (pathname === "/a") return <Page />;
  if (pathname === "/b") return <p>page b</p>;
  if (pathname === "/c") return <p>page c</p>;
  return null;
}

function renderApp() {
  renderWithRouter(
    <>
      <ScrollToTop />
      <Pages />
    </>,
    "/a",
  );
}

describe("scroll like full page loads", () => {
  it("a navigation starts at the top of the page, where the messages are", async () => {
    const scrollTo = vi.fn();
    vi.stubGlobal("scrollTo", scrollTo);
    renderApp();
    scrollTo.mockClear();
    await userEvent.click(screen.getByRole("link", { name: "to b" }));
    await screen.findByText("page b");
    expect(scrollTo).toHaveBeenCalledWith(0, 0);
  });

  it("a link with a hash is left to the page", async () => {
    const scrollTo = vi.fn();
    vi.stubGlobal("scrollTo", scrollTo);
    renderApp();
    scrollTo.mockClear();
    await userEvent.click(screen.getByRole("link", { name: "to c" }));
    await screen.findByText("page c");
    expect(scrollTo).not.toHaveBeenCalled();
  });

  it("an action that stays on the page scrolls up to its messages", async () => {
    const scrollTo = vi.fn();
    vi.stubGlobal("scrollTo", scrollTo);
    renderApp();
    scrollTo.mockClear();
    await act(() => userEvent.click(screen.getByRole("button", { name: "act" })));
    await vi.waitFor(() => expect(scrollTo).toHaveBeenCalledWith(0, 0));
  });

  it("opening a dialog in the URL keeps the list where it is", async () => {
    const scrollTo = vi.fn();
    vi.stubGlobal("scrollTo", scrollTo);
    renderApp();
    scrollTo.mockClear();
    await userEvent.click(screen.getByRole("link", { name: "open dialog" }));
    expect(scrollTo).not.toHaveBeenCalled();
  });

  it("an action of a dialog doesn't scroll the list behind it", async () => {
    const scrollTo = vi.fn();
    vi.stubGlobal("scrollTo", scrollTo);
    renderApp();
    scrollTo.mockClear();
    await act(() => userEvent.click(screen.getByRole("button", { name: "save in dialog" })));
    await new Promise((r) => setTimeout(r, 50));
    await act(() => userEvent.click(screen.getByRole("button", { name: "fail in dialog" })));
    await new Promise((r) => setTimeout(r, 50));
    expect(scrollTo).not.toHaveBeenCalled();
  });
});
