import { createLink, type LinkComponent } from "@tanstack/react-router";
import type { AnchorHTMLAttributes, Ref } from "react";

type AnchorProps = AnchorHTMLAttributes<HTMLAnchorElement> & {
  /** Whether the link is to the page on screen: the page decides (`aria-current="page"`, or `"true"` for the filters that always had it). */
  current?: boolean | "true";
  ref?: Ref<HTMLAnchorElement>;
};

/** The anchor under PlainLink: TanStack's forced active state (`aria-current`, `data-status`) is dropped. */
function Anchor({ current, "aria-current": _forced, ...rest }: AnchorProps) {
  const { "data-status": _status, ...props } = rest as AnchorProps & { "data-status"?: string };
  return <a {...props} aria-current={current === "true" ? "true" : current ? "page" : undefined} />;
}

const Base = createLink(Anchor);

/**
 * TanStack's typed Link without its active state: TanStack marks `aria-current="page"` (and a class "active") on any
 * link whose URL contains the current one, over the page's own; here only `current` says which link is current
 * (tabs, a row's dialog link, a filter).
 */
export const PlainLink: LinkComponent<typeof Anchor> = (props) => <Base activeProps={{}} {...props} />;
