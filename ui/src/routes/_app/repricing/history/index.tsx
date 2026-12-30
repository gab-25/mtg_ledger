import { createFileRoute } from "@tanstack/react-router";
import RepricingHistoryPage from "@/pages/RepricingHistoryPage";
import { repricingHistorySearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/_app/repricing/history/")({
  validateSearch: repricingHistorySearch,
  search: { middlewares: [onlySchemaKeys(repricingHistorySearch)] },
  component: RepricingHistoryPage,
});
