import { createFileRoute } from "@tanstack/react-router";
import CardTraderPage from "@/pages/CardTraderPage";
import { syncSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/_app/cardtrader")({
  validateSearch: syncSearch,
  search: { middlewares: [onlySchemaKeys(syncSearch)] },
  component: CardTraderPage,
});
