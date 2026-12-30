import { createFileRoute } from "@tanstack/react-router";
import StartScreen from "@/screens/StartScreen";

/** The scan screens have no sidebar. */
export const Route = createFileRoute("/scan/")({ component: StartScreen });
