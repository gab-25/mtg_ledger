import { createFileRoute } from "@tanstack/react-router";
import GameRoute from "@/layout/GameRoute";
import ReviewScreen from "@/screens/ReviewScreen";

export const Route = createFileRoute("/$game/scan/$uuid/review")({
  component: () => (
    <GameRoute standalone>
      <ReviewScreen />
    </GameRoute>
  ),
});
