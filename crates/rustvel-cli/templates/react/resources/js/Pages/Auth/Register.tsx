import { Head, Link } from "@inertiajs/react";

import { Field } from "@/components/field";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { useValidatedForm } from "@/lib/forms";
import SiteLayout from "@/layouts/site-layout";
import { registerSchema } from "@/types/generated";

export default function Register() {
  const form = useValidatedForm(registerSchema, { name: "", email: "", password: "", password_confirmation: "" });
  const set = (key: keyof typeof form.data) => (e: React.ChangeEvent<HTMLInputElement>) => form.setData(key, e.target.value);

  return (
    <SiteLayout>
      <Head title="Register" />
      <Card>
        <CardHeader>
          <CardTitle>Create an account</CardTitle>
          <CardDescription>It takes a minute.</CardDescription>
        </CardHeader>
        <CardContent>
          <form className="grid gap-4" onSubmit={form.send("post", "/register", { reset: ["password", "password_confirmation"] })} noValidate>
            <Field label="Name" autoComplete="name" value={form.data.name} onChange={set("name")} error={form.errors.name} />
            <Field label="Email" type="email" autoComplete="email" value={form.data.email} onChange={set("email")} error={form.errors.email} />
            <Field label="Password" type="password" autoComplete="new-password" hint="At least 8 characters." value={form.data.password} onChange={set("password")} error={form.errors.password} />
            <Field label="Confirm password" type="password" autoComplete="new-password" value={form.data.password_confirmation} onChange={set("password_confirmation")} error={form.errors.password_confirmation} />
            <Button disabled={form.processing}>Register</Button>
            <p className="text-center text-sm text-muted-foreground">
              Already registered? <Link href="/login" className="underline">Sign in</Link>
            </p>
          </form>
        </CardContent>
      </Card>
    </SiteLayout>
  );
}
