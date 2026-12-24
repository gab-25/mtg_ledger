import { createFileRoute } from "@tanstack/react-router";
import GameRoute from "@/layout/GameRoute";
import StartScreen from "@/screens/StartScreen";

/** The scan screens have no sidebar: an unknown game is Not found in a layout of its own. */
export const Route = createFileRoute("/$game/scan/")({
  component: () => (
    <GameRoute standalone>
      <StartScreen />
    </GameRoute>
  ),
});
