import { Link, usePage } from "@inertiajs/react";
import type { ReactNode } from "react";

import { ThemeToggle } from "@/components/theme-toggle";
import { useFlashToast } from "@/components/toaster";
import { buttonVariants } from "@/components/ui/button";
import type { SharedProps } from "@/types";

/** The shell for pages anyone can see: the welcome page, sign in, register. */
export default function SiteLayout({ children, width = "max-w-md" }: { children: ReactNode; width?: string }) {
  const { appName, auth, flash } = usePage<SharedProps>().props;
  useFlashToast(flash.status);

  return (
    <div className="flex min-h-screen flex-col">
      <header className="sticky top-0 z-10 flex items-center justify-between border-b border-border bg-background/90 px-[max(5vw,1rem)] py-3.5 backdrop-blur">
        <Link href="/" className="flex items-center gap-2.5 text-xl font-bold tracking-tight">
          <img src="/favicon.svg" alt="" className="size-[30px]" />
          {appName}
        </Link>
        <nav className="flex items-center gap-2">
          <ThemeToggle />
          {auth.user ? (
            <Link href="/dashboard" className={buttonVariants({ variant: "outline", size: "sm" })}>
              Dashboard
            </Link>
          ) : (
            <>
              <Link href="/login" className={buttonVariants({ variant: "ghost", size: "sm" })}>
                Sign in
              </Link>
              <Link href="/register" className={buttonVariants({ size: "sm" })}>
                Register
              </Link>
            </>
          )}
        </nav>
      </header>
      <main className={`mx-auto w-full flex-1 px-4 py-10 ${width}`}>{children}</main>
    </div>
  );
}
