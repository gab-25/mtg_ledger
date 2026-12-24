import { useEffect } from "react";
import { type ErrorComponentProps } from "@tanstack/react-router";
import { PlainLink } from "@/router/PlainLink";
import { Button } from "@/components/ui/button";
import { HINT } from "@/lib/styles";
import { cn } from "@/lib/utils";
import { useShownGame } from "../game";
import { useDocumentTitle } from "../hooks/useDocumentTitle";
import { PageHead } from "./Header";

/**
 * The router's default `errorComponent`: a page that failed to render shows this in its place, inside the layout of
 * its route (the sidebar stays), instead of emptying the whole app.
 */
export default function ErrorPage({ error }: ErrorComponentProps) {
  const game = useShownGame();
  useDocumentTitle("Something went wrong");
  useEffect(() => {
    console.error(error);
  }, [error]);
  return (
    <>
      <PageHead title="Something went wrong" />
      <p className={cn(HINT, "m-0")}>This page could not be shown. Reload it, or go back to the overview.</p>
      <div className="mt-4 flex gap-2">
        <Button variant="primary" onClick={() => location.reload()}>Reload</Button>
        <Button asChild>
          <PlainLink to="/$game/overview" params={{ game }}>Back to overview</PlainLink>
        </Button>
      </div>
    </>
  );
}
