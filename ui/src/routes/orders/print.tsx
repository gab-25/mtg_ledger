import { createFileRoute } from "@tanstack/react-router";
import PackingSlipsPrint from "@/pages/PackingSlipsPrint";
import { printSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/orders/print")({
  validateSearch: printSearch,
  search: { middlewares: [onlySchemaKeys(printSearch)] },
  component: PackingSlipsPrint,
});
