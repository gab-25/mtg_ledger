import { createFileRoute } from "@tanstack/react-router";
import SalePage from "@/pages/SalePage";
import { saleSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/_app/sale")({
  validateSearch: saleSearch,
  search: { middlewares: [onlySchemaKeys(saleSearch)] },
  component: SalePage,
});
