import { createFileRoute } from "@tanstack/react-router";
import PickListPrint from "@/pages/PickListPrint";
import { printSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/orders/pick-list")({
  validateSearch: printSearch,
  search: { middlewares: [onlySchemaKeys(printSearch)] },
  component: PickListPrint,
});
