import { createFileRoute, stripSearchParams } from "@tanstack/react-router";
import CollectionPage from "@/pages/CollectionPage";
import { collectionSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/_app/$game/inventory")({
  validateSearch: collectionSearch,
  search: { middlewares: [onlySchemaKeys(collectionSearch), stripSearchParams({ view: "all" })] },
  component: CollectionPage,
});
