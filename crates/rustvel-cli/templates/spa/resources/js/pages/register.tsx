import { useQueryClient } from "@tanstack/react-query";
import { Link } from "react-router-dom";

import { Field } from "@/components/field";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { api } from "@/lib/api";
import { useApiForm } from "@/lib/forms";
import { registerSchema } from "@/types/generated";

export default function Register() {
  const queryClient = useQueryClient();
  const form = useApiForm(registerSchema, { name: "", email: "", password: "", password_confirmation: "" }, async (data) => {
    const me = await api("/auth/register", { method: "POST", body: data });
    queryClient.setQueryData(["me"], me);
  });

  return (
    <main className="mx-auto max-w-md px-4 py-16">
      <Card>
        <CardHeader>
          <CardTitle>Create an account</CardTitle>
          <CardDescription>It takes a minute.</CardDescription>
        </CardHeader>
        <CardContent>
          <form className="grid gap-4" onSubmit={form.onSubmit} noValidate>
            <Field label="Name" autoComplete="name" value={form.data.name} onChange={(e) => form.set("name", e.target.value)} error={form.errors.name} />
            <Field label="Email" type="email" autoComplete="email" value={form.data.email} onChange={(e) => form.set("email", e.target.value)} error={form.errors.email} />
            <Field label="Password" type="password" autoComplete="new-password" hint="At least 8 characters." value={form.data.password} onChange={(e) => form.set("password", e.target.value)} error={form.errors.password} />
            <Field label="Confirm password" type="password" autoComplete="new-password" value={form.data.password_confirmation} onChange={(e) => form.set("password_confirmation", e.target.value)} error={form.errors.password_confirmation} />
            <Button disabled={form.processing}>Register</Button>
            <p className="text-center text-sm text-muted-foreground">
              Already registered? <Link to="/login" className="underline">Sign in</Link>
            </p>
          </form>
        </CardContent>
      </Card>
    </main>
  );
}
