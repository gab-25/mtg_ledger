import { createFileRoute } from "@tanstack/react-router";
import SyncPage from "@/pages/SyncPage";
import { syncSearch } from "@/router/schemas";
import { onlySchemaKeys } from "@/router/search";

export const Route = createFileRoute("/_app/$game/sync")({
  validateSearch: syncSearch,
  search: { middlewares: [onlySchemaKeys(syncSearch)] },
  component: SyncPage,
});
