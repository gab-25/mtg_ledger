import { createFileRoute } from "@tanstack/react-router";
import ReviewScreen from "@/screens/ReviewScreen";

export const Route = createFileRoute("/scan/$uuid/review")({ component: ReviewScreen });
