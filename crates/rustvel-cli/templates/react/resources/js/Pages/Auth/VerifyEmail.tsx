import { Head, useForm } from "@inertiajs/react";

import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import SiteLayout from "@/layouts/site-layout";

export default function VerifyEmail() {
  const form = useForm({});

  return (
    <SiteLayout>
      <Head title="Verify your email" />
      <Card>
        <CardHeader>
          <CardTitle>Verify your email</CardTitle>
          <CardDescription>We've sent a link to your email address. Click it to finish setting up your account.</CardDescription>
        </CardHeader>
        <CardContent>
          <form onSubmit={(e) => { e.preventDefault(); form.post("/email/verification-notification"); }}>
            <Button variant="outline" disabled={form.processing}>Send the link again</Button>
          </form>
        </CardContent>
      </Card>
    </SiteLayout>
  );
}
