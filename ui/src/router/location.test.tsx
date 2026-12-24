import { createMemoryHistory, createRootRoute, createRoute, createRouter, Outlet, RouterProvider, useNavigate } from "@tanstack/react-router";
import { act, render, screen, waitFor } from "@testing-library/react";
import { useCommittedLocation } from "./location";
import { routerOptions, setUpRouter } from "./index";

let go: (to: string) => void = () => {};
const seenOnA: string[] = [];

function PageA() {
  const pathname = useCommittedLocation((l) => l.pathname);
  const search = useCommittedLocation((l) => l.searchStr);
  const navigate = useNavigate();
  go = (to) => void navigate({ href: to });
  seenOnA.push(pathname + search);
  return <p>page a</p>;
}

describe("committed location", () => {
  it("the page on screen keeps its own URL while the next one loads", async () => {
    let finish: () => void = () => {};
    const slow = new Promise<void>((resolve) => (finish = resolve));
    const root = createRootRoute({ component: () => <Outlet /> });
    const routeTree = root.addChildren([
      createRoute({ getParentRoute: () => root, path: "/a", component: PageA }),
      createRoute({ getParentRoute: () => root, path: "/b", loader: () => slow, component: () => <p>page b</p> }),
    ]);
    const router = createRouter({ ...routerOptions, routeTree, history: createMemoryHistory({ initialEntries: ["/a?x=1"] }) });
    setUpRouter(router);
    render(<RouterProvider router={router} />);
    await screen.findByText("page a");
    act(() => go("/b?y=2"));
    await waitFor(() => expect(router.state.location.pathname).toBe("/b"));
    await new Promise((r) => setTimeout(r, 20));
    expect(screen.getByText("page a")).toBeInTheDocument();
    expect(new Set(seenOnA)).toEqual(new Set(["/a?x=1"]));
    await act(async () => finish());
    expect(await screen.findByText("page b")).toBeInTheDocument();
  });

  it("the browser's scroll restoration goes back to auto after a page is restored from the back/forward cache", () => {
    const root = createRootRoute({ component: () => <Outlet /> });
    const router = createRouter({ ...routerOptions, routeTree: root.addChildren([]), history: createMemoryHistory() });
    setUpRouter(router);
    window.history.scrollRestoration = "manual";
    const restored = new Event("pageshow");
    Object.defineProperty(restored, "persisted", { value: true });
    window.dispatchEvent(restored);
    expect(window.history.scrollRestoration).toBe("auto");
  });
});
