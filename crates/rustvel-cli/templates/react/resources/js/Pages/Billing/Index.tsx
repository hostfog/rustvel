import { Head, router } from "@inertiajs/react";
import { Check } from "lucide-react";
import { useState } from "react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "@/components/ui/card";
import AppLayout from "@/layouts/app-layout";

interface Plan {
  key: string;
  name: string;
  price: string;
  features: string[];
  /** False until the plan's Stripe price id is in config/billing.toml. */
  available: boolean;
}

interface Props {
  plans: Plan[];
  subscription: { plan: string; status: string; ends_at: string | null; on_trial: boolean } | null;
  configured: boolean;
}

export default function Billing({ plans, subscription, configured }: Props) {
  const [busy, setBusy] = useState(false);

  return (
    <AppLayout title="Billing">
      <Head title="Billing" />
      {!configured && (
        <p className="mb-6 rounded-md border border-border bg-muted p-4 text-sm">
          Stripe isn't set up yet. Add <code>STRIPE_SECRET</code> and the plans' price ids to <code>.env</code>, then the buttons below work.
        </p>
      )}
      {subscription && (
        <Card className="mb-6 max-w-xl">
          <CardHeader>
            <CardTitle>
              Your plan: {subscription.plan} <Badge variant={subscription.status === "active" || subscription.on_trial ? "success" : "warning"}>{subscription.on_trial ? "trial" : subscription.status}</Badge>
            </CardTitle>
            {subscription.ends_at && <CardDescription>Ends on {subscription.ends_at}.</CardDescription>}
          </CardHeader>
          <CardFooter>
            <Button variant="outline" onClick={() => router.post("/billing/portal")}>Manage billing</Button>
          </CardFooter>
        </Card>
      )}
      <div className="grid gap-4 md:grid-cols-3">
        {plans.map((plan) => (
          <Card key={plan.key}>
            <CardHeader>
              <CardTitle>{plan.name}</CardTitle>
              <CardDescription className="text-2xl font-bold text-foreground">{plan.price}</CardDescription>
            </CardHeader>
            <CardContent>
              <ul className="grid gap-2 text-sm">
                {plan.features.map((feature) => (
                  <li key={feature} className="flex items-center gap-2">
                    <Check className="size-4 text-success" />
                    {feature}
                  </li>
                ))}
              </ul>
            </CardContent>
            <CardFooter>
              <Button
                className="w-full"
                disabled={!plan.available || busy || subscription?.plan === plan.name}
                onClick={() => router.post("/billing/checkout", { plan: plan.key }, { onStart: () => setBusy(true), onFinish: () => setBusy(false) })}
              >
                {subscription?.plan === plan.name ? "Current plan" : "Choose " + plan.name}
              </Button>
            </CardFooter>
          </Card>
        ))}
      </div>
    </AppLayout>
  );
}
