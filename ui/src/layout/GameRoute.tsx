import { useEffect, type ReactNode } from "react";
import { Outlet } from "@tanstack/react-router";
import { useGames } from "../api/games";
import PageState from "../components/PageState";
import { rememberGame, useGame } from "../game";
import NotFoundPage from "../pages/NotFoundPage";
import Layout from "./Layout";

/**
 * `/:game/…`: only the games the API lists exist; the one opened is remembered for `/`. Inside the layout the unknown
 * game's page is Not found; the scan screens (`standalone`, no layout, their screen as `children`) wrap it in one.
 */
export default function GameRoute({ standalone = false, children }: { standalone?: boolean; children?: ReactNode }) {
  const game = useGame();
  const { data: games, error } = useGames();
  const known = games?.some((g) => g.slug === game) ?? false;
  useEffect(() => {
    if (known) rememberGame(game);
  }, [known, game]);
  if (!games) return <PageState error={error} />;
  if (!known) {
    const page = <NotFoundPage games={games} />;
    return standalone ? <Layout>{page}</Layout> : page;
  }
  return children ?? <Outlet />;
}
