// /api/games/: the trading card games the catalog holds.
import { useQuery } from "@tanstack/react-query";
import { request } from "./client";

export type Game = { slug: string; name: string };

export const getGames = () => request<Game[]>("GET", "games/");

/** The list never changes while the app is open. */
export const useGames = () => useQuery({ queryKey: ["games"], queryFn: getGames, staleTime: Infinity });
