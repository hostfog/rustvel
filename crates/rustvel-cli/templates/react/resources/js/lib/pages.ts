import type { ComponentType } from "react";

type Page = { default: ComponentType & { layout?: unknown } };

const pages = import.meta.glob<Page>("../Pages/**/*.tsx", { eager: true });

/**
 * Pages are files: `Pages/Account/Profile.tsx` is the page `Account/Profile`, which a controller renders with
 * `inertia::render("Account/Profile", props)`. Adding a file adds a page; only the route is written in Rust.
 */
export function resolvePage(name: string): Page {
  const page = pages[`../Pages/${name}.tsx`];
  if (!page) throw new Error(`No page at resources/js/Pages/${name}.tsx`);
  return page;
}
