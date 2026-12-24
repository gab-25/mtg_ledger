import { createFileRoute } from "@tanstack/react-router";
import CatalogPage from "@/pages/CatalogPage";
import { catalogSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/_app/$game/catalog")({
  validateSearch: catalogSearch,
  search: { middlewares: [onlySchemaKeys(catalogSearch)] },
  component: CatalogPage,
});
