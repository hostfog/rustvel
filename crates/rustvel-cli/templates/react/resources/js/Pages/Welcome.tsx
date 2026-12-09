import { Link, usePage } from "@inertiajs/react";
import { Database, Gauge, ShieldCheck } from "lucide-react";

import { buttonVariants } from "@/components/ui/button";
import SiteLayout from "@/layouts/site-layout";
import type { SharedProps } from "@/types";

const features = [
  { icon: Gauge, title: "Fast by default", text: "A Rust server answers in milliseconds and uses a few megabytes of memory." },
  { icon: Database, title: "Everything included", text: "Database, queues, mail, billing, search and live updates are already wired up." },
  { icon: ShieldCheck, title: "Safe to change", text: "Rust and TypeScript check your code before it runs, and share their types." },
];

export default function Welcome() {
  const { appName, auth } = usePage<SharedProps>().props;
  return (
    <SiteLayout width="max-w-4xl">
      <section className="py-12 text-center">
        <h1 className="text-5xl font-bold tracking-tight">{appName}</h1>
        <p className="mx-auto mt-4 max-w-xl text-lg text-muted-foreground">
          Your Rustvel app is running with React. Edit <code className="rounded bg-muted px-1.5 py-0.5 text-sm">resources/js/Pages/Welcome.tsx</code> to begin.
        </p>
        <div className="mt-8 flex justify-center gap-3">
          <Link href={auth.user ? "/dashboard" : "/register"} className={buttonVariants()}>
            {auth.user ? "Open the dashboard" : "Create an account"}
          </Link>
        </div>
      </section>
      <section className="grid gap-4 sm:grid-cols-3">
        {features.map(({ icon: Icon, title, text }) => (
          <div key={title} className="rounded-xl border border-border bg-card p-5">
            <Icon className="mb-3 size-5 text-primary" />
            <h2 className="font-semibold">{title}</h2>
            <p className="mt-1 text-sm text-muted-foreground">{text}</p>
          </div>
        ))}
      </section>
    </SiteLayout>
  );
}
