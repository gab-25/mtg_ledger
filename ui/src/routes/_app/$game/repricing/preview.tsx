import { createFileRoute } from "@tanstack/react-router";
import { RepricingPreviewPage } from "@/pages/RepricingPage";
import { repricingPreviewSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/_app/$game/repricing/preview")({
  validateSearch: repricingPreviewSearch,
  search: { middlewares: [onlySchemaKeys(repricingPreviewSearch)] },
  component: RepricingPreviewPage,
});
