import { Head } from "@inertiajs/react";

import { Field } from "@/components/field";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { useValidatedForm } from "@/lib/forms";
import SiteLayout from "@/layouts/site-layout";
import { resetPasswordSchema } from "@/types/generated";

export default function ResetPassword({ token, email }: { token: string; email?: string }) {
  const form = useValidatedForm(resetPasswordSchema, { token, email: email ?? "", password: "", password_confirmation: "" });
  const set = (key: "email" | "password" | "password_confirmation") => (e: React.ChangeEvent<HTMLInputElement>) => form.setData(key, e.target.value);

  return (
    <SiteLayout>
      <Head title="Choose a new password" />
      <Card>
        <CardHeader>
          <CardTitle>Choose a new password</CardTitle>
        </CardHeader>
        <CardContent>
          <form className="grid gap-4" onSubmit={form.send("post", "/reset-password", { reset: ["password", "password_confirmation"] })} noValidate>
            <Field label="Email" type="email" autoComplete="email" value={form.data.email} onChange={set("email")} error={form.errors.email} />
            <Field label="New password" type="password" autoComplete="new-password" value={form.data.password} onChange={set("password")} error={form.errors.password} />
            <Field label="Confirm password" type="password" autoComplete="new-password" value={form.data.password_confirmation} onChange={set("password_confirmation")} error={form.errors.password_confirmation} />
            <Button disabled={form.processing}>Reset password</Button>
          </form>
        </CardContent>
      </Card>
    </SiteLayout>
  );
}
