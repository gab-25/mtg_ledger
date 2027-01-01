import { createFileRoute, redirect } from "@tanstack/react-router";

/** The old address of the CardTrader page: saved links keep working, with their search. */
export const Route = createFileRoute("/_app/sync")({
  beforeLoad: ({ search }) => {
    throw redirect({ to: "/cardtrader", search, replace: true });
  },
});
