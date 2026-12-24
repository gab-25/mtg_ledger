import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createMemoryHistory,
  createRootRoute,
  createRoute,
  createRouter,
  Outlet,
  RouterProvider,
  type AnyRoute,
  type AnyRouter,
} from "@tanstack/react-router";
import { render } from "@testing-library/react";
import { createContext, useContext, useState, type ReactNode } from "react";
import * as account from "../api/account";
import type { Me } from "../api/account";
import { GAMES } from "./fixtures";
import { NotificationsProvider } from "../notifications";
import { makeQueryClient } from "../queryClient";
import { createAppRouter, routerOptions, setUpRouter } from "../router";

/** A logged-in user for pages: the test file must vi.mock("../api/account") (or the right relative path). */
export function me(counts: Partial<Me["counts"]> = {}, user: Partial<Me["user"]> = {}): Me {
  return {
    user: {
      username: "gab", first_name: "", last_name: "", full_name: "", email: "", is_staff: false,
      date_joined: "2026-01-05T10:00:00Z", last_login: null, shop_name: "", ...user,
    },
    counts: { pending_changes: 0, orders_to_ship: 0, copies: 0, live_listings: 0, orders_to_pack: 0, shipment_problems: 0, rules_on: 0, rules_total: 0, lots_to_process: 0, ...counts },
    markets: [
      { code: "cm", name: "Cardmarket", connected: false, status: "off", last_sync: null, handle: "" },
      { code: "ct", name: "CardTrader", connected: false, status: "off", last_sync: null, handle: "" },
    ],
    extension: { paired: false, last_seen_at: null },
  };
}

export function mockMe(value: Me = me()) {
  vi.mocked(account.getMe).mockResolvedValue(value);
}

/**
 * GET /api/games/ answers GAMES (the game route needs it); any other fetch goes on to the real one. Page tests mock
 * their own api modules, so they never reach it.
 */
export function stubGames() {
  const real = globalThis.fetch;
  vi.stubGlobal("fetch", (input: RequestInfo | URL, init?: RequestInit) =>
    String(input).endsWith("/api/games/")
      ? Promise.resolve(new Response(JSON.stringify(GAMES), { headers: { "Content-Type": "application/json" } }))
      : real(input, init),
  );
}

/** What renders beside the routes, inside the router (`InnerWrap` stays the same component). */
const Beside = createContext<ReactNode>(null);

function InnerWrap({ children }: { children: ReactNode }) {
  return (
    <>
      {children}
      {useContext(Beside)}
    </>
  );
}

function renderRouter(router: AnyRouter, beside?: ReactNode) {
  return render(
    <QueryClientProvider client={makeQueryClient()}>
      <Beside.Provider value={beside}>
        <RouterProvider router={router} InnerWrap={InnerWrap} />
      </Beside.Provider>
    </QueryClientProvider>,
  );
}

/**
 * The whole app at `path`, with a fresh query cache; `extra` (a probe, a link) is rendered beside it, in the router
 * but outside the root route, so outside NotificationsProvider (no `<Messages />` or `useNotify` there).
 */
export function renderPage(path: string, extra?: ReactNode) {
  stubGames();
  return renderRouter(createAppRouter(createMemoryHistory({ initialEntries: [path] })), extra);
}

/** A router with the app's options on test routes, at `path` in a memory history. */
function testRouter(routeTree: AnyRoute, path: string): AnyRouter {
  const router = createRouter({ ...routerOptions, routeTree, history: createMemoryHistory({ initialEntries: [path] }) });
  setUpRouter(router);
  return router;
}

/** Any path: `ui` is beside the routes, so it renders at once. */
function anyPathRouter(path: string): AnyRouter {
  const root = createRootRoute();
  return testRouter(root.addChildren([createRoute({ getParentRoute: () => root, path: "$", component: () => null })]), path);
}

/**
 * `ui` at `path` (any path) inside a router, the messages' provider and a fresh query cache: for components and
 * hooks that read the location or navigate. They see no path params: see renderWithRoutes.
 */
export function renderWithRouter(ui: ReactNode, path = "/") {
  return renderRouter(anyPathRouter(path), <NotificationsProvider>{ui}</NotificationsProvider>);
}

/**
 * A few pages by TanStack path (`/$game/scan/$uuid`), starting at `path`: their components read the params. They
 * render after the router's first load (`findBy…`).
 */
export function renderWithRoutes(routes: Record<string, ReactNode>, path: string) {
  const root = createRootRoute({ component: () => <NotificationsProvider><Outlet /></NotificationsProvider> });
  const children = Object.entries(routes).map(([routePath, ui]) =>
    createRoute({ getParentRoute: () => root, path: routePath, component: () => ui }),
  );
  return renderRouter(testRouter(root.addChildren(children), path));
}

/** The app's providers around `children`, at `path` (any path; no path params): a router, the messages, a query cache. */
export function Providers({ path, children, client }: { path: string; children: ReactNode; client?: QueryClient }) {
  const [router] = useState(() => anyPathRouter(path));
  const [queries] = useState(() => client ?? makeQueryClient());
  return (
    <QueryClientProvider client={queries}>
      <Beside.Provider value={<NotificationsProvider>{children}</NotificationsProvider>}>
        <RouterProvider router={router} InnerWrap={InnerWrap} />
      </Beside.Provider>
    </QueryClientProvider>
  );
}

/** A renderHook wrapper: the app's providers at `path`, with `client`. */
export function routerWrapper(client = makeQueryClient(), path = "/") {
  return function Wrapper({ children }: { children: ReactNode }) {
    return <Providers path={path} client={client}>{children}</Providers>;
  };
}
