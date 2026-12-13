import { Head, Link } from "@inertiajs/react";

import { Field } from "@/components/field";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Checkbox } from "@/components/ui/checkbox";
import { useValidatedForm } from "@/lib/forms";
import SiteLayout from "@/layouts/site-layout";
import { loginSchema } from "@/types/generated";

export default function Login() {
  const form = useValidatedForm(loginSchema, { email: "", password: "", remember: false });

  return (
    <SiteLayout>
      <Head title="Sign in" />
      <Card>
        <CardHeader>
          <CardTitle>Sign in</CardTitle>
          <CardDescription>Welcome back.</CardDescription>
        </CardHeader>
        <CardContent>
          <form className="grid gap-4" onSubmit={form.send("post", "/login", { reset: ["password"] })} noValidate>
            <Field label="Email" type="email" autoComplete="email" value={form.data.email} onChange={(e) => form.setData("email", e.target.value)} error={form.errors.email} />
            <Field label="Password" type="password" autoComplete="current-password" value={form.data.password} onChange={(e) => form.setData("password", e.target.value)} error={form.errors.password} />
            <label className="flex items-center gap-2 text-sm">
              <Checkbox checked={!!form.data.remember} onChange={(e) => form.setData("remember", e.target.checked)} />
              Remember me
            </label>
            <Button disabled={form.processing}>Sign in</Button>
            <p className="text-center text-sm text-muted-foreground">
              <Link href="/forgot-password" className="underline">Forgot your password?</Link> · <Link href="/register" className="underline">Create an account</Link>
            </p>
          </form>
        </CardContent>
      </Card>
    </SiteLayout>
  );
}
