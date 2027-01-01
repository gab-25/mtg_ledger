import { useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError } from "../api/client";
import { getShip, startShip, type ShipRequest, type ShipStatus } from "../api/ship";

export const POLL_INTERVAL = 1000;

export const BUSY_TEXT = "A sync is running: try again when it ends.";
export const NEEDS_USER_TEXT = "Fix the CardTrader token in Settings, then try again.";

/**
 * How a run ended: the last status (null when it never started), why it did not go through, if so, and `aborted` when
 * the page was left while the job was still running (the job goes on in the backend; nothing is known of its end).
 */
export type ShipOutcome = { status: ShipStatus | null; problem: string | null; aborted: boolean };

/**
 * Marks orders shipped through the backend job: starts it, follows it every second while it runs, and reloads the
 * orders, shipments and account at the end. `problem` is why the run did not go through (a sync is running, the
 * CardTrader token needs fixing, the job failed, the request failed), null otherwise.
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
    async (orders: ShipRequest[]): Promise<ShipOutcome> => {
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
          why = NEEDS_USER_TEXT;
        }
      } catch (err) {
        if (err instanceof ApiError && err.status === 409 && err.code === "busy") {
          // Another shipment is running (its own text), or a sync.
          why = /shipment is already running/i.test(err.message) ? err.message : BUSY_TEXT;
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
