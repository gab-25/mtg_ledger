import { createFileRoute } from "@tanstack/react-router";
import LocationsPage from "@/pages/LocationsPage";
import { locationsSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/_app/$game/locations")({
  validateSearch: locationsSearch,
  search: { middlewares: [onlySchemaKeys(locationsSearch)] },
  component: LocationsPage,
});
