import { createFileRoute } from "@tanstack/react-router";
import { cameraSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";
import CameraScreen from "@/screens/CameraScreen";

export const Route = createFileRoute("/scan/$uuid/")({
  validateSearch: cameraSearch,
  search: { middlewares: [onlySchemaKeys(cameraSearch)] },
  component: CameraScreen,
});
