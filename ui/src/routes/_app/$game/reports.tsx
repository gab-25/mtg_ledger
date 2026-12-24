import { createFileRoute, stripSearchParams } from "@tanstack/react-router";
import ReportsPage from "@/pages/ReportsPage";
import { DEFAULT_RANGE, reportsSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/_app/$game/reports")({
  validateSearch: reportsSearch,
  search: { middlewares: [onlySchemaKeys(reportsSearch), stripSearchParams({ range: DEFAULT_RANGE })] },
  component: ReportsPage,
});
