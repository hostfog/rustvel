import { Head } from "@inertiajs/react";

import { Field } from "@/components/field";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { useValidatedForm } from "@/lib/forms";
import SiteLayout from "@/layouts/site-layout";
import { forgotPasswordSchema } from "@/types/generated";

export default function ForgotPassword() {
  const form = useValidatedForm(forgotPasswordSchema, { email: "" });

  return (
    <SiteLayout>
      <Head title="Reset your password" />
      <Card>
        <CardHeader>
          <CardTitle>Reset your password</CardTitle>
          <CardDescription>We'll email you a link to choose a new one.</CardDescription>
        </CardHeader>
        <CardContent>
          <form className="grid gap-4" onSubmit={form.send("post", "/forgot-password")} noValidate>
            <Field label="Email" type="email" autoComplete="email" value={form.data.email} onChange={(e) => form.setData("email", e.target.value)} error={form.errors.email} />
            <Button disabled={form.processing}>Email me a reset link</Button>
          </form>
        </CardContent>
      </Card>
    </SiteLayout>
  );
}
