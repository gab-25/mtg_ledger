import { createFileRoute, stripSearchParams } from "@tanstack/react-router";
import OrdersPage from "@/pages/OrdersPage";
import { DEFAULT_ORDER_TAB, ordersSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/_app/$game/orders/")({
  validateSearch: ordersSearch,
  search: { middlewares: [onlySchemaKeys(ordersSearch), stripSearchParams({ tab: DEFAULT_ORDER_TAB })] },
  component: OrdersPage,
});
