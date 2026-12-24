import { createFileRoute } from "@tanstack/react-router";
import GameRoute from "@/layout/GameRoute";
import { cameraSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";
import CameraScreen from "@/screens/CameraScreen";

export const Route = createFileRoute("/$game/scan/$uuid/")({
  validateSearch: cameraSearch,
  search: { middlewares: [onlySchemaKeys(cameraSearch)] },
  component: () => (
    <GameRoute standalone>
      <CameraScreen />
    </GameRoute>
  ),
});
