import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useParams } from "@tanstack/react-router";
import { getMe, type Me } from "../api/account";
import { useGames } from "../api/games";

/**
 * The user, with the counters of the game in the URL, on every page (mockup: the sidebar shows the chosen game's
 * copies and listings also on Orders); all games outside a game URL and for a game the API doesn't list, which it
 * would refuse. On a game page it waits for the games list to know which.
 */
export function useMe() {
  const route = useParams({ strict: false }).game;
  const { data: games, isError } = useGames();
  const game = route && games?.some((g) => g.slug === route) ? route : undefined;
  const client = useQueryClient();
  return useQuery({
    queryKey: ["me", game ?? null], queryFn: () => getMe(game),
    enabled: !route || games !== undefined || isError,
    // The layout stays up while another game's (or every game's) counters load: any user already loaded will do.
    placeholderData: (previous) =>
      previous ?? client.getQueriesData<Me>({ queryKey: ["me"] }).find(([, data]) => data)?.[1],
  });
}
