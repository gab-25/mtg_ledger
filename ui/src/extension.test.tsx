import { act, renderHook, waitFor } from "@testing-library/react";
import { ping, requestShip, resetExtension, useExtension } from "./extension";
import { makeQueryClient } from "./queryClient";
import { routerWrapper } from "./test/renderPage";

/**
 * A fake content script: window.postMessage is mocked, the page's messages go to `answer`, and its reply is
 * dispatched as the extension's message on this window (jsdom's own postMessage leaves `source` null).
 */
function fakeExtension(answer: (data: { type: string; market?: string }) => object | object[] | null) {
  const spy = vi.spyOn(window, "postMessage").mockImplementation((data: { type: string; market?: string }) => {
    const reply = answer(data);
    for (const r of reply ? [reply].flat() : []) setTimeout(() => window.dispatchEvent(extensionMessage(r)));
  });
  return () => spy.mockRestore();
}

const extensionMessage = (data: object) => new MessageEvent("message", { data, source: window, origin: window.location.origin });

let stop: () => void = () => {};
beforeEach(() => resetExtension());
afterEach(() => stop());

describe("ping", () => {
  it("resolves with the extension's pong", async () => {
    stop = fakeExtension((d) => (d.type === "cardledger:ping" ? { type: "cardledger:pong", version: "0.1.0", paired: true } : null));
    await expect(ping()).resolves.toEqual({ version: "0.1.0", paired: true });
  });

  it("resolves null when nothing answers within the timeout", async () => {
    await expect(ping(50)).resolves.toBeNull();
  });
});

describe("requestShip", () => {
  const order = { market: "cm" as const, market_order_id: "1234567", tracking_code: "RR1IT" };

  it("posts the order with an id and resolves with the result carrying that id", async () => {
    const seen: object[] = [];
    stop = fakeExtension((d) => {
      seen.push(d);
      return [
        // Another request's answer first: ignored.
        { type: "cardledger:ship-result", id: "someone-else", market: "cm", market_order_id: "1234567", ok: false },
        { type: "cardledger:ship-result", id: (d as { id?: string }).id, market: "cm", market_order_id: "1234567", ok: true },
      ];
    });
    await expect(requestShip(order)).resolves.toEqual({ market: "cm", market_order_id: "1234567", ok: true, error: undefined });
    expect(seen[0]).toMatchObject({ type: "cardledger:ship", ...order, id: expect.any(String) });
  });

  it("without an id the answer is matched on the order", async () => {
    stop = fakeExtension(() => [
      { type: "cardledger:ship-result", market: "cm", market_order_id: "999", ok: true },
      { type: "cardledger:ship-result", market: "cm", market_order_id: "1234567", ok: false, error: "Not found" },
    ]);
    await expect(requestShip(order)).resolves.toEqual({ market: "cm", market_order_id: "1234567", ok: false, error: "Not found" });
  });

  it("times out with an error", async () => {
    await expect(requestShip(order, 50)).resolves.toEqual({
      market: "cm", market_order_id: "1234567", ok: false, error: "The extension did not answer.",
    });
  });
});

describe("useExtension", () => {
  function wrapper(client = makeQueryClient()) {
    return routerWrapper(client);
  }

  it("is not available when the extension does not answer", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const { result } = renderHook(() => useExtension(), { wrapper: wrapper() });
      expect(result.current.checking).toBe(true);
      await act(async () => { vi.advanceTimersByTime(1000); });
      expect(result.current).toMatchObject({ checking: false, available: false, paired: false, version: null });
    } finally {
      vi.useRealTimers();
    }
  });

  it("reports the extension and never asks it to sync", async () => {
    const seen: { type: string }[] = [];
    stop = fakeExtension((d) => {
      seen.push(d);
      return d.type === "cardledger:ping" ? { type: "cardledger:pong", version: "1.2.0", paired: true } : null;
    });
    const { result } = renderHook(() => useExtension(), { wrapper: wrapper() });
    await waitFor(() => expect(result.current.available).toBe(true));
    expect(result.current).toMatchObject({ paired: true, version: "1.2.0" });
    // The markets are synced only from the extension's popup: the page has no way to start one.
    expect(result.current).not.toHaveProperty("sync");
    expect(seen.map((d) => d.type)).not.toContain("cardledger:sync");
  });

  it("ignores messages from other windows", async () => {
    const { result } = renderHook(() => useExtension(), { wrapper: wrapper() });
    act(() => {
      window.dispatchEvent(new MessageEvent("message", { data: { type: "cardledger:pong", paired: true }, source: null }));
    });
    expect(result.current).toMatchObject({ available: false, checking: true });
  });
});
