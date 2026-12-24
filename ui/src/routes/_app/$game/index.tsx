import { createFileRoute, Navigate } from "@tanstack/react-router";

export const Route = createFileRoute("/_app/$game/")({ component: GameHome });

/** `/<game>`: the game's Overview, as `/` is the Overview of the game opened last. */
function GameHome() {
  const { game } = Route.useParams();
  return <Navigate replace to="/$game/overview" params={{ game }} />;
}
