import { createFileRoute, Navigate } from "@tanstack/react-router";
import { useGames } from "@/api/games";
import { knownGame, lastGame } from "@/game";

export const Route = createFileRoute("/")({ component: HomeRedirect });

/** `/`: the Overview of the game opened last, or of the default one when the API no longer lists it. */
function HomeRedirect() {
  const { data: games, isError } = useGames();
  if (!games && !isError) return null;
  return <Navigate replace to="/$game/overview" params={{ game: knownGame(lastGame(), games) }} />;
}
