import { useQueryClient } from "@tanstack/react-query";
import { Link } from "react-router-dom";

import { Field } from "@/components/field";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { api } from "@/lib/api";
import { useApiForm } from "@/lib/forms";
import { loginSchema } from "@/types/generated";

export default function Login() {
  const queryClient = useQueryClient();
  const form = useApiForm(loginSchema, { email: "", password: "" }, async (data) => {
    const me = await api("/auth/login", { method: "POST", body: data });
    queryClient.setQueryData(["me"], me);
  });

  return (
    <main className="mx-auto max-w-md px-4 py-16">
      <Card>
        <CardHeader>
          <CardTitle>Sign in</CardTitle>
          <CardDescription>Welcome back.</CardDescription>
        </CardHeader>
        <CardContent>
          <form className="grid gap-4" onSubmit={form.onSubmit} noValidate>
            <Field label="Email" type="email" autoComplete="email" value={form.data.email} onChange={(e) => form.set("email", e.target.value)} error={form.errors.email ?? form.errors.form} />
            <Field label="Password" type="password" autoComplete="current-password" value={form.data.password} onChange={(e) => form.set("password", e.target.value)} error={form.errors.password} />
            <Button disabled={form.processing}>Sign in</Button>
            <p className="text-center text-sm text-muted-foreground">
              New here? <Link to="/register" className="underline">Create an account</Link>
            </p>
          </form>
        </CardContent>
      </Card>
    </main>
  );
}
