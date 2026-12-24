import { Badge } from "@/components/ui/badge";
import { cn } from "@/lib/utils";

/** "Out of catalog": the printing the catalog no longer lists (kept because it is held or was listed), nothing otherwise. */
export default function RetiredBadge({ inCatalog, className }: { inCatalog: boolean; className?: string }) {
  if (inCatalog) return null;
  return (
    <Badge variant="neutral" title="No longer in the catalog" className={cn("min-h-5 px-1.5 text-[10.5px]", className)}>
      Out of catalog
    </Badge>
  );
}
