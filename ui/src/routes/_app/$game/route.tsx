import { createFileRoute } from "@tanstack/react-router";
import GameRoute from "@/layout/GameRoute";

export const Route = createFileRoute("/_app/$game")({ component: GameRoute });
