import { useRouter } from "@tanstack/react-router";
import type { AnchorHTMLAttributes, MouseEvent, Ref } from "react";

type HrefLinkProps = AnchorHTMLAttributes<HTMLAnchorElement> & { href: string; ref?: Ref<HTMLAnchorElement> };

/**
 * A link to a path the server gave (an alert's `href`), not a route known here: a plain left click navigates in the
 * app (`navigate({ href })`), a new tab, a download… are the browser's. Links to the app's own routes are `PlainLink`.
 */
export function HrefLink({ href, onClick, target, ...rest }: HrefLinkProps) {
  const router = useRouter();
  const handleClick = (event: MouseEvent<HTMLAnchorElement>) => {
    onClick?.(event);
    if (
      event.defaultPrevented ||
      event.button !== 0 ||
      event.metaKey || event.altKey || event.ctrlKey || event.shiftKey ||
      (target && target !== "_self")
    ) return;
    event.preventDefault();
    void router.navigate({ href });
  };
  return <a {...rest} href={href} target={target} onClick={handleClick} />;
}
