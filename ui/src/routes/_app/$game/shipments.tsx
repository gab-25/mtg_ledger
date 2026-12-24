import { createFileRoute, stripSearchParams } from "@tanstack/react-router";
import ShipmentsPage from "@/pages/ShipmentsPage";
import { DEFAULT_SHIPMENT_TAB, shipmentsSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/_app/$game/shipments")({
  validateSearch: shipmentsSearch,
  search: { middlewares: [onlySchemaKeys(shipmentsSearch), stripSearchParams({ tab: DEFAULT_SHIPMENT_TAB })] },
  component: ShipmentsPage,
});
