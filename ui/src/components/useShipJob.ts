import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError } from "../api/client";
import type { Market } from "../api/sale";
import { getShip, startShip, type ShipRequest, type ShipStatus } from "../api/ship";
import { marketName } from "./MarketBadge";

export const POLL_INTERVAL = 1000;

const names = (markets: Market[]) => [...new Set(markets)].map(marketName).join(" and ");

export const busyText = (markets: Market[]) => `A sync of ${names(markets)} is running: try again when it ends.`;
export const needsUserText = (markets: Market[]) =>
  `Log in or confirm you're human in the ${names(markets)} window, then try again.`;

/**
 * How a run ended: the last status (null when it never started), why it did not go through, if so, and `aborted` when
 * the page was left while the job was still running (the job goes on in the backend; nothing is known of its end).
 */
export type ShipOutcome = { status: ShipStatus | null; problem: string | null; aborted: boolean };

/**
 * Marks orders shipped through the backend job: starts it, follows it every second while it runs, and reloads the
 * orders, shipments and account at the end. `problem` is why the run did not go through (a sync of the market is
 * running, the market's window needs the user, the job failed, the request failed), null otherwise.
 */
export function useShipJob() {
  const queryClient = useQueryClient();
  const [status, setStatus] = useState<ShipStatus | null>(null);
  const [running, setRunning] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => { mounted.current = false; };
  }, []);

  const run = useCallback(
    async (orders: ShipRequest[], markets: Market[]): Promise<ShipOutcome> => {
      setRunning(true);
      setProblem(null);
      let current: ShipStatus | null = null;
      let why: string | null = null;
      let aborted = false;
      try {
        current = await startShip(orders);
        if (mounted.current) setStatus(current);
        while (current.state === "running" && mounted.current) {
          await new Promise((r) => setTimeout(r, POLL_INTERVAL));
          current = await getShip();
          if (mounted.current) setStatus(current);
        }
        if (current.state === "running") {
          aborted = true;
        } else if (current.state === "failed" && current.error) {
          why = current.error;
        } else if (current.needs_user) {
          const stuck = current.results.filter((r) => !r.ok && r.market).map((r) => r.market as Market);
          why = needsUserText(stuck.length ? stuck : markets);
        }
      } catch (err) {
        if (err instanceof ApiError && err.status === 409 && err.code === "busy") {
          // Another shipment is running (its own text), or a sync of one of the markets.
          why = /shipment is already running/i.test(err.message) ? err.message : busyText(markets);
        } else {
          why = err instanceof Error ? err.message : "The shipment could not be started.";
        }
        current = null;
      }
      if (mounted.current) {
        setProblem(why);
        setRunning(false);
      }
      await queryClient.invalidateQueries();
      return { status: current, problem: why, aborted };
    },
    [queryClient],
  );

  return { run, status, running, problem };
}
