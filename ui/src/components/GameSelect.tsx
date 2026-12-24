import { useNavigate } from "@tanstack/react-router";
import { useCommittedLocation } from "@/router/location";
import { useGames } from "../api/games";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { cn } from "@/lib/utils";
import { rememberGame, splitGamePath, switchGamePath, useShownGame } from "../game";

/** The game in three letters, for the sidebar of icons: its words' initials ("MTG"), or one word's first letters. */
export function gameShort(name: string): string {
  const words = name.split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  const short = words.length > 1 ? words.slice(0, 3).map((w) => w[0]).join("") : (words[0] ?? "").slice(0, 3);
  return short.toUpperCase();
}

/**
 * The game switcher, the same for every page: there is always one game, never "all", and it is the one of the URL.
 * In the sidebar, at the head of the pages it filters. It moves to the same page of the chosen game
 * (`switchGamePath`); on a page without the game in the URL (Not found) it stays and remembers the game.
 */
export default function GameSelect({ className }: { className?: string }) {
  const { data: games } = useGames();
  const game = useShownGame();
  // The page on screen's URL, not the one a navigation is loading.
  const href = useCommittedLocation((l) => l.href);
  const navigate = useNavigate();
  if (!games) return null;
  function choose(slug: string) {
    rememberGame(slug);
    // `switchGamePath` keeps a string: the same page of the other game, whichever page it is.
    if (splitGamePath(href)) void navigate({ href: switchGamePath(href, slug) });
    // Re-rendered in place so that what shows the game (the sidebar links) reads the new one.
    else void navigate({ href, replace: true });
  }
  return (
    <Select value={game} onValueChange={choose}>
      <SelectTrigger aria-label="Game" className={cn("bg-surface-2 font-semibold", className)}>
        {/* Under 1100px the sidebar is a column of icons: the game shows in three letters. */}
        {/* The trigger clamps its direct `select-value` child: this one, so it can also hide under 1100px. */}
        <span data-slot="select-value" className="max-[1099px]:hidden!"><SelectValue /></span>
        <span aria-hidden="true" className="hidden max-[1099px]:inline">{gameShort(games.find((g) => g.slug === game)?.name ?? game)}</span>
      </SelectTrigger>
      <SelectContent>
        {games.map((g) => (
          <SelectItem key={g.slug} value={g.slug}>{g.name}</SelectItem>
        ))}
      </SelectContent>
    </Select>
  );
}
