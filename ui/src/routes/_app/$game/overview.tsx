import { createFileRoute, stripSearchParams } from "@tanstack/react-router";
import OverviewPage from "@/pages/OverviewPage";
import { DEFAULT_PERIOD, overviewSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/_app/$game/overview")({
  validateSearch: overviewSearch,
  search: { middlewares: [onlySchemaKeys(overviewSearch), stripSearchParams({ period: DEFAULT_PERIOD })] },
  component: OverviewPage,
});
