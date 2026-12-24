/**
 * The bridge to the CardLedger browser extension. Its content script runs on the CardLedger origin and talks to the
 * page with window.postMessage:
 *   page → `{type: "cardledger:ping"}`            extension → `{type: "cardledger:pong", version, paired}`
 *   page → `{type: "cardledger:ship", id, market, market_order_id, tracking_code, game}`
 *                                    extension → `{type: "cardledger:ship-result", id, market, market_order_id, ok, error}`
 *   (the extension marks the order shipped on the market, then tells CardLedger itself: /api/extension/shipped/)
 * No pong within PING_TIMEOUT means the extension is not installed (or not enabled on this site). The extension may
 * also post a pong on its own (e.g. after being paired): it updates the state the same way. The page never starts a
 * sync: the markets are synced only from the extension's own popup.
 */
import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useSyncExternalStore } from "react";
import type { Market } from "./components/MarketBadge";
import { marketName } from "./components/MarketBadge";
import { useNotify } from "./notifications";

export const PING_TIMEOUT = 1000;
/** Marking an order shipped on the market: a few page loads, human-paced. */
export const SHIP_TIMEOUT = 2 * 60 * 1000;

export type ShipRequest = { market: Market; market_order_id: string; tracking_code?: string; game?: string };
export type ShipResult = { market: Market; market_order_id: string; ok: boolean; error?: string };

export type ExtensionState = {
  /** null while the first ping is in flight. */
  available: boolean | null;
  paired: boolean;
  version: string | null;
};

const INITIAL: ExtensionState = { available: null, paired: false, version: null };

let state = INITIAL;
let pinged = false;
let listening = false;
const subscribers = new Set<() => void>();

function set(next: Partial<ExtensionState>) {
  state = { ...state, ...next };
  subscribers.forEach((fn) => fn());
}

type Data = { type?: unknown; [key: string]: unknown };

/** Messages posted on this window (by the page or the content script), never by frames or other origins. */
function ours(e: MessageEvent): Data | null {
  if (e.source !== window || (e.origin && e.origin !== window.location.origin)) return null;
  const data = e.data as Data | null;
  return data && typeof data === "object" && typeof data.type === "string" ? data : null;
}

function onPong(e: MessageEvent) {
  const data = ours(e);
  if (data?.type !== "cardledger:pong") return;
  set({ available: true, paired: Boolean(data.paired), version: typeof data.version === "string" ? data.version : null });
}

function listen() {
  if (listening) return;
  listening = true;
  window.addEventListener("message", onPong);
}

function post(message: Record<string, unknown>) {
  window.postMessage(message, window.location.origin);
}

/** Asks the extension whether it is there: resolves to its answer, or null after PING_TIMEOUT. */
export function ping(timeout = PING_TIMEOUT): Promise<{ version: string | null; paired: boolean } | null> {
  listen();
  return new Promise((resolve) => {
    const done = (value: { version: string | null; paired: boolean } | null) => {
      clearTimeout(timer);
      window.removeEventListener("message", onMessage);
      if (!value && state.available === null) set({ available: false });
      resolve(value);
    };
    const onMessage = (e: MessageEvent) => {
      const data = ours(e);
      if (data?.type === "cardledger:pong")
        done({ version: typeof data.version === "string" ? data.version : null, paired: Boolean(data.paired) });
    };
    const timer = setTimeout(() => done(null), timeout);
    window.addEventListener("message", onMessage);
    post({ type: "cardledger:ping" });
  });
}

let nextShipId = 1;

/** Asks the extension to mark an order shipped on its market; resolves with its result (never rejects). */
export function requestShip(order: ShipRequest, timeout = SHIP_TIMEOUT): Promise<ShipResult> {
  const id = `ship-${Date.now()}-${nextShipId++}`;
  const { market, market_order_id } = order;
  return new Promise((resolve) => {
    const done = (result: ShipResult) => {
      clearTimeout(timer);
      window.removeEventListener("message", onMessage);
      resolve(result);
    };
    const onMessage = (e: MessageEvent) => {
      const data = ours(e);
      if (data?.type !== "cardledger:ship-result") return;
      // The answer to this request: by its id, or (an extension that doesn't echo ids) by the order.
      const mine = data.id !== undefined && data.id !== null
        ? data.id === id
        : data.market === market && data.market_order_id === market_order_id;
      if (!mine) return;
      done({ market, market_order_id, ok: Boolean(data.ok), error: typeof data.error === "string" ? data.error : undefined });
    };
    const timer = setTimeout(() => done({ market, market_order_id, ok: false, error: "The extension did not answer." }), timeout);
    window.addEventListener("message", onMessage);
    post({ type: "cardledger:ship", id, ...order });
  });
}

function subscribe(fn: () => void) {
  subscribers.add(fn);
  return () => subscribers.delete(fn);
}

/** Pings again (e.g. after pairing): the state follows the answer. */
export function refreshExtension() {
  pinged = true;
  return ping();
}

/** Tests only: forget the extension (state, first ping). */
export function resetExtension() {
  state = INITIAL;
  pinged = false;
  window.removeEventListener("message", onPong);
  listening = false;
}

/** What the page knows of the extension (installed, paired, version), and `ship(order)`. */
export function useExtension() {
  const current = useSyncExternalStore(subscribe, () => state);
  const queryClient = useQueryClient();
  const notify = useNotify();

  useEffect(() => {
    listen();
    if (!pinged) {
      pinged = true;
      void ping();
    }
  }, []);

  /**
   * Marks an order shipped through the extension: its result is shown as a message and every query reloads. With
   * `navigates`, the caller leaves the page on success and the message is shown on the next one.
   */
  const ship = useCallback(
    async (order: ShipRequest, options?: { navigates?: boolean }) => {
      const result = await requestShip(order);
      const name = marketName(order.market);
      notify([
        result.ok
          ? { level: "success", text: `Order marked as shipped on ${name}.` }
          : { level: "error", text: `The order could not be marked as shipped on ${name}${result.error ? `: ${result.error}` : "."}` },
      ], { afterNavigation: result.ok && Boolean(options?.navigates) });
      await queryClient.invalidateQueries();
      return result;
    },
    [notify, queryClient],
  );

  return {
    available: current.available === true,
    /** Still waiting for the first answer. */
    checking: current.available === null,
    paired: current.paired,
    version: current.version,
    ship,
  };
}
