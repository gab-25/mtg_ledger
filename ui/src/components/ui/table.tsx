import * as React from "react";
import { cn } from "@/lib/utils";

/** `framed={false}`: no border or background of its own, for a table inside a panel (TablePanel). */
function Table({ className, framed = true, ...props }: React.ComponentProps<"table"> & { framed?: boolean }) {
  return (
    <div
      data-slot="table-container"
      className={cn("relative w-full overflow-x-auto", framed && "rounded-[12px] border border-line bg-card print:border-[#999] print:bg-transparent")}
    >
      <table data-slot="table" className={cn("w-full border-collapse font-sans text-sm", className)} {...props} />
    </div>
  );
}

function TableHeader({ className, ...props }: React.ComponentProps<"thead">) {
  return (
    <thead
      data-slot="table-header"
      className={cn("bg-surface-2 text-left text-[11px] font-semibold tracking-[.04em] text-text-3 uppercase print:bg-transparent print:text-[#444]", className)}
      {...props}
    />
  );
}

function TableBody({ className, ...props }: React.ComponentProps<"tbody">) {
  return <tbody data-slot="table-body" className={className} {...props} />;
}

function TableRow({ className, ...props }: React.ComponentProps<"tr">) {
  return <tr data-slot="table-row" className={cn("[tbody_&]:border-t [tbody_&]:border-line [tbody_&:first-child]:border-t-0 [tbody_&]:hover:bg-row-hover", className)} {...props} />;
}

function TableHead({ className, ...props }: React.ComponentProps<"th">) {
  return <th data-slot="table-head" className={cn("border-b border-line px-3 py-2.5 font-semibold whitespace-nowrap first:pl-4 last:pr-4", className)} {...props} />;
}

function TableCell({ className, ...props }: React.ComponentProps<"td">) {
  return <td data-slot="table-cell" className={cn("px-3 py-2 first:pl-4 last:pr-4", className)} {...props} />;
}

export { Table, TableBody, TableCell, TableHead, TableHeader, TableRow };
