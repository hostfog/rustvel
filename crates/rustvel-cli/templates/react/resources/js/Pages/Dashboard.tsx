import { Link } from "@inertiajs/react";
import { KeyRound, MailCheck, ShieldCheck } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import AppLayout from "@/layouts/app-layout";
import type { User } from "@/types/generated";

interface Props {
  user: User;
  stats: { tokens: number; two_factor: boolean; verified: boolean };
}

export default function Dashboard({ user, stats }: Props) {
  const cards = [
    { icon: MailCheck, title: "Email", value: stats.verified ? "Verified" : "Not verified", ok: stats.verified, href: "/account/profile" },
    { icon: ShieldCheck, title: "Two-factor sign in", value: stats.two_factor ? "On" : "Off", ok: stats.two_factor, href: "/account/security" },
    { icon: KeyRound, title: "API tokens", value: String(stats.tokens), ok: true, href: "/account/tokens" },
  ];

  return (
    <AppLayout title="Dashboard">
      <p className="mb-6 text-muted-foreground">
        Welcome, {user.name}. You're signed in as {user.email}.
      </p>
      <div className="grid gap-4 sm:grid-cols-3">
        {cards.map(({ icon: Icon, title, value, ok, href }) => (
          <Link key={title} href={href}>
            <Card className="transition-colors hover:bg-muted/50">
              <CardHeader>
                <Icon className="size-5 text-primary" />
                <CardTitle className="pt-2">{title}</CardTitle>
                <CardDescription>
                  <Badge variant={ok ? "success" : "warning"}>{value}</Badge>
                </CardDescription>
              </CardHeader>
            </Card>
          </Link>
        ))}
      </div>
      <Card className="mt-6">
        <CardHeader>
          <CardTitle>Make it yours</CardTitle>
          <CardDescription>This page is resources/js/Pages/Dashboard.tsx. The numbers come from home_controller::dashboard in Rust.</CardDescription>
        </CardHeader>
        <CardContent className="text-sm text-muted-foreground">
          Add pages with <code className="rounded bg-muted px-1.5 py-0.5">rustvel make:page Projects/Index</code>, then a route in routes/web.rs.
        </CardContent>
      </Card>
    </AppLayout>
  );
}
