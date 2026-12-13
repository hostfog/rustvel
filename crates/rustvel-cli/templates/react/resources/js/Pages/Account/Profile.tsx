import { Head } from "@inertiajs/react";

import { Field } from "@/components/field";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import AppLayout from "@/layouts/app-layout";
import { useValidatedForm } from "@/lib/forms";
import type { User } from "@/types/generated";
import { updateProfileSchema } from "@/types/generated";

export default function Profile({ user }: { user: User }) {
  const form = useValidatedForm(updateProfileSchema, { name: user.name, email: user.email });

  return (
    <AppLayout title="Profile">
      <Head title="Profile" />
      <Card className="max-w-xl">
        <CardHeader>
          <CardTitle>Profile</CardTitle>
          <CardDescription>
            {user.email_verified_at ? <Badge variant="success">Email verified</Badge> : <Badge variant="warning">Email not verified</Badge>}
          </CardDescription>
        </CardHeader>
        <CardContent>
          <form className="grid gap-4" onSubmit={form.send("put", "/account/profile")} noValidate>
            <Field label="Name" value={form.data.name} onChange={(e) => form.setData("name", e.target.value)} error={form.errors.name} />
            <Field
              label="Email"
              type="email"
              hint="Changing it means confirming the new address."
              value={form.data.email}
              onChange={(e) => form.setData("email", e.target.value)}
              error={form.errors.email}
            />
            <div>
              <Button disabled={form.processing || !form.isDirty}>Save</Button>
            </div>
          </form>
        </CardContent>
      </Card>
    </AppLayout>
  );
}
