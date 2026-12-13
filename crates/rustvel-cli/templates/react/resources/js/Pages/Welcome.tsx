import { Head, Link, usePage } from "@inertiajs/react";
import { BookOpen, Globe, LayoutTemplate } from "lucide-react";

import { ThemeToggle } from "@/components/theme-toggle";
import type { SharedProps } from "@/types";

const pill =
  "flex h-10 items-center justify-center gap-2 rounded-full border px-4 text-sm font-medium transition-colors sm:h-12 sm:px-5 sm:text-base";

export default function Welcome() {
  const { appName, auth } = usePage<SharedProps>().props;

  return (
    <div className="grid min-h-screen grid-rows-[20px_1fr_20px] items-center justify-items-center gap-16 p-8 pb-20 font-sans sm:p-20">
      <Head title="Welcome" />
      <nav className="absolute top-4 right-[max(5vw,1rem)] flex items-center gap-4 text-sm">
        {auth.user ? (
          <Link href="/dashboard" className="hover:underline hover:underline-offset-4">
            Dashboard
          </Link>
        ) : (
          <>
            <Link href="/login" className="hover:underline hover:underline-offset-4">
              Sign in
            </Link>
            <Link href="/register" className="hover:underline hover:underline-offset-4">
              Register
            </Link>
          </>
        )}
        <ThemeToggle />
      </nav>

      <main className="row-start-2 flex flex-col items-center gap-8 sm:items-start">
        <div className="flex items-center gap-3 text-3xl font-semibold tracking-[-0.04em]">
          <img src="/favicon.svg" alt="" className="size-[38px]" />
          {appName}
        </div>
        <ol className="list-inside list-decimal text-center font-mono text-sm/6 sm:text-left">
          <li className="mb-2 tracking-[-0.01em]">
            Get started by editing{" "}
            <code className="rounded bg-black/[.05] px-1 py-0.5 font-mono font-semibold dark:bg-white/[.06]">
              resources/js/Pages/Welcome.tsx
            </code>
            .
          </li>
          <li className="tracking-[-0.01em]">
            Save and see your changes instantly with{" "}
            <code className="rounded bg-black/[.05] px-1 py-0.5 font-mono font-semibold dark:bg-white/[.06]">rustvel dev</code>.
          </li>
        </ol>

        <div className="flex flex-col items-center gap-4 sm:flex-row">
          <a
            href="https://rustvel.com/docs/deployment.html"
            className={`${pill} border-transparent bg-foreground text-background hover:bg-[#383838] dark:hover:bg-[#ccc]`}
          >
            <img src="/favicon.svg" alt="" className="size-5" />
            Deploy now
          </a>
          <a
            href="https://rustvel.com/docs/react.html"
            className={`${pill} border-black/[.08] hover:border-transparent hover:bg-[#f2f2f2] sm:min-w-44 dark:border-white/[.145] dark:hover:bg-[#1a1a1a]`}
          >
            Read our docs
          </a>
        </div>
      </main>

      <footer className="row-start-3 flex flex-wrap items-center justify-center gap-6 text-sm">
        <a className="flex items-center gap-2 hover:underline hover:underline-offset-4" href="https://rustvel.com/docs/routing.html">
          <BookOpen className="size-4 opacity-80" aria-hidden />
          Learn
        </a>
        <a
          className="flex items-center gap-2 hover:underline hover:underline-offset-4"
          href="https://github.com/hostfog/rustvel/tree/main/examples"
        >
          <LayoutTemplate className="size-4 opacity-80" aria-hidden />
          Examples
        </a>
        <a className="flex items-center gap-2 hover:underline hover:underline-offset-4" href="https://rustvel.com">
          <Globe className="size-4 opacity-80" aria-hidden />
          Go to rustvel.com →
        </a>
      </footer>
    </div>
  );
}
