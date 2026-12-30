import { createFileRoute, stripSearchParams } from "@tanstack/react-router";
import PurchasesPage from "@/pages/PurchasesPage";
import { DEFAULT_PURCHASE_TAB, purchasesSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/_app/purchases")({
  validateSearch: purchasesSearch,
  search: { middlewares: [onlySchemaKeys(purchasesSearch), stripSearchParams({ tab: DEFAULT_PURCHASE_TAB })] },
  component: PurchasesPage,
});
