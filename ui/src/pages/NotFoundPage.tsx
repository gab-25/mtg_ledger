import { PlainLink } from "@/router/PlainLink";
import type { Game } from "../api/games";
import { PageHead } from "../components/Header";
import { HINT } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { useDocumentTitle } from "../hooks/useDocumentTitle";

/** A page that does not exist, or an object that is not yours (the API answered 404). With `games`, the game in the URL is unknown. */
export default function NotFoundPage({ games }: { games?: Game[] }) {
  useDocumentTitle("Not found");
  return (
    <>
      <PageHead title="Not found" />
      <p className={cn(HINT, "m-0")}>This page does not exist.</p>
      {games && (
        <ul className="m-0 mt-4 flex list-none flex-col gap-2 p-0">
          {games.map((g) => (
            <li key={g.slug}>
              <PlainLink to="/$game" params={{ game: g.slug }}>{g.name}</PlainLink>
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
