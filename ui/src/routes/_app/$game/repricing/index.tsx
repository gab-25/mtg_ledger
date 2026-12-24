import { createFileRoute } from "@tanstack/react-router";
import RepricingPage from "@/pages/RepricingPage";
import { repricingSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/_app/$game/repricing/")({
  validateSearch: repricingSearch,
  search: { middlewares: [onlySchemaKeys(repricingSearch)] },
  component: RepricingPage,
});
