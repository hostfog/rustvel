import { Head } from "@inertiajs/react";
import { useState } from "react";

import { Field } from "@/components/field";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { useValidatedForm } from "@/lib/forms";
import SiteLayout from "@/layouts/site-layout";
import { twoFactorChallengeSchema } from "@/types/generated";

export default function TwoFactorChallenge() {
  const [recovery, setRecovery] = useState(false);
  const form = useValidatedForm(twoFactorChallengeSchema, { code: "" });

  return (
    <SiteLayout>
      <Head title="Two-factor sign in" />
      <Card>
        <CardHeader>
          <CardTitle>Two-factor sign in</CardTitle>
          <CardDescription>
            {recovery ? "Enter one of your recovery codes." : "Enter the six digits from your authenticator app."}
          </CardDescription>
        </CardHeader>
        <CardContent>
          <form className="grid gap-4" onSubmit={form.send("post", "/two-factor-challenge")} noValidate>
            <Field
              label={recovery ? "Recovery code" : "Code"}
              inputMode={recovery ? "text" : "numeric"}
              autoComplete="one-time-code"
              autoFocus
              value={form.data.code}
              onChange={(e) => form.setData("code", e.target.value)}
              error={form.errors.code}
            />
            <Button disabled={form.processing}>Continue</Button>
            <button type="button" className="text-sm text-muted-foreground underline" onClick={() => { setRecovery(!recovery); form.setData("code", ""); }}>
              {recovery ? "Use the app instead" : "Use a recovery code"}
            </button>
          </form>
        </CardContent>
      </Card>
    </SiteLayout>
  );
}
