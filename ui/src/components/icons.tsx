// SVG icons of the sidebar and pages (from cardledger_core's former templates).

import type { ReactNode } from "react";

/** The mark: a trading card (name bar, art with a dragon, type line, text box) drawn from the deck, on a blue tile. */
export const Logo = ({ size = 30 }: { size?: number }) => (
  <svg width={size} height={size} viewBox="0 0 32 32" aria-hidden="true">
    <rect width="32" height="32" rx="7" fill="#2F63E6" />
    <rect x="6.5" y="7" width="13" height="18" rx="2.2" transform="rotate(-12 13 16)" fill="#9DB8FF" opacity=".6" />
    <rect x="11.5" y="7" width="13" height="18" rx="2.2" fill="#FFFFFF" />
    <g fill="#2F63E6">
      <rect x="13" y="8.6" width="10" height="1.8" rx=".5" />
      <rect x="13" y="11.2" width="10" height="6.6" rx=".6" opacity=".35" />
      <path d="M14.4 17.8l.4-2.2.8-2-1-1.6 2 .9 1.6-.5 2.2.6 1.4.6-.4.6-2 .2 1.8.8-2.2.2-1.4.4-.2 2zM14.9 15.2l-.8-.3 1-.4z M15.3 14l-.7-.5 1-.1z" />
      <circle cx="18.5" cy="13.4" r=".35" fill="#FFFFFF" />
      <rect x="13" y="18.6" width="10" height="1.3" rx=".4" />
      <rect x="13" y="20.7" width="10" height="3" rx=".5" opacity=".3" />
    </g>
  </svg>
);

/** The name next to the mark: "MTG" bold, "Ledger" regular. */
export const Wordmark = ({ className }: { className?: string }) => (
  <span className={className} style={{ letterSpacing: "-.01em" }}>
    <span className="font-bold">MTG</span>{" "}
    <span className="font-normal">Ledger</span>
  </span>
);

const Icon = ({ children, size = 18, stroke = "currentColor" }: { children: ReactNode; size?: number; stroke?: string }) => (
  <svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke={stroke} strokeWidth="2" aria-hidden="true">
    {children}
  </svg>
);

export const NavOverview = () => (
  <Icon>
    <path d="M4 20V10M10 20V4M16 20v-7M22 20H2" />
  </Icon>
);

export const MoreIcon = () => (
  <Icon>
    <path d="M5 12h.01M12 12h.01M19 12h.01" strokeWidth="3" strokeLinecap="round" />
  </Icon>
);

export const NavCollection = () => (
  <Icon>
    <rect x="3" y="3" width="7" height="9" rx="1" />
    <rect x="14" y="3" width="7" height="9" rx="1" />
    <rect x="3" y="15" width="7" height="6" rx="1" />
    <rect x="14" y="15" width="7" height="6" rx="1" />
  </Icon>
);

export const NavSale = () => (
  <Icon>
    <path d="M20 12l-8 8-9-9V3h8z" />
    <circle cx="7.5" cy="7.5" r="1.5" />
  </Icon>
);

export const NavCards = () => (
  <Icon>
    <rect x="7" y="3" width="12" height="16" rx="1.5" />
    <path d="M4 7v12.5A1.5 1.5 0 0 0 5.5 21H15" />
  </Icon>
);

export const PackageIcon = ({ size = 18, stroke = "currentColor" }: { size?: number; stroke?: string }) => (
  <Icon size={size} stroke={stroke}>
    <path d="M3 7l9-4 9 4v10l-9 4-9-4z" />
    <path d="M3 7l9 4 9-4M12 11v10" />
  </Icon>
);

export const LogoutIcon = () => (
  <Icon>
    <path d="M9 21H5a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h4" />
    <path d="M16 17l5-5-5-5M21 12H9" />
  </Icon>
);

export const SearchIcon = () => (
  <Icon size={16}>
    <circle cx="11" cy="11" r="7" />
    <path d="M21 21l-5-5" />
  </Icon>
);

export const ClearIcon = () => (
  <Icon size={14}>
    <path d="M18 6L6 18M6 6l12 12" />
  </Icon>
);

export const ScanIcon = ({ size = 18 }: { size?: number }) => (
  <Icon size={size}>
    <path d="M3 8V5a2 2 0 0 1 2-2h3M16 3h3a2 2 0 0 1 2 2v3M21 16v3a2 2 0 0 1-2 2h-3M8 21H5a2 2 0 0 1-2-2v-3" />
    <rect x="8" y="7" width="8" height="10" rx="1" />
  </Icon>
);

export const PlusIcon = () => (
  <Icon size={16}>
    <path d="M12 5v14M5 12h14" />
  </Icon>
);

export const UploadIcon = () => (
  <Icon size={16}>
    <path d="M12 15V3M7 8l5-5 5 5M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4" />
  </Icon>
);

export const DownloadIcon = () => (
  <Icon size={16}>
    <path d="M12 3v12M7 10l5 5 5-5M4 15v4a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-4" />
  </Icon>
);

export const TrashIcon = () => (
  <Icon size={16}>
    <path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3" />
  </Icon>
);

export const PencilIcon = () => (
  <Icon size={16}>
    <path d="M4 20h4L19 9a2.8 2.8 0 0 0-4-4L4 16v4zM13.5 6.5l4 4" />
  </Icon>
);

export const TagIcon = () => (
  <Icon size={16}>
    <path d="M3 12V4a1 1 0 0 1 1-1h8l9 9-9 9-9-9z" />
    <circle cx="7.5" cy="7.5" r="1.5" />
  </Icon>
);

/** Inventory tab (phone): three lines, the last one short. */
export const NavInventory = () => (
  <Icon>
    <path d="M4 7h16M4 12h16M4 17h10" />
  </Icon>
);

/** Listings row (More): lines with a down arrow. */
export const ListingsIcon = () => (
  <Icon>
    <path d="M4 6h16M4 12h16M4 18h10M18 16l2 2 2-2" />
  </Icon>
);

/** Catalog row (More): a book. */
export const CatalogIcon = () => (
  <Icon>
    <path d="M5 4h10a2 2 0 0 1 2 2v14H7a2 2 0 0 1-2-2zM9 8h4" />
  </Icon>
);

/** A right chevron, at the end of a list row that leads somewhere. */
export const ChevronRightIcon = ({ size = 14 }: { size?: number }) => (
  <Icon size={size}>
    <path d="m9 6 6 6-6 6" />
  </Icon>
);
