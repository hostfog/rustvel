import { Head, useForm } from "@inertiajs/react";
import { Trash2 } from "lucide-react";

import { Field } from "@/components/field";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import AppLayout from "@/layouts/app-layout";
import { useValidatedForm } from "@/lib/forms";
import { createTokenSchema } from "@/types/generated";

interface Token {
  id: number;
  name: string;
  last_used_at: string | null;
  created_at: string | null;
}

export default function Tokens({ tokens, new_token }: { tokens: Token[]; new_token: string | null }) {
  const form = useValidatedForm(createTokenSchema, { name: "" });
  const revoke = useForm({});

  return (
    <AppLayout title="API tokens">
      <Head title="API tokens" />
      <div className="grid max-w-3xl gap-6">
        <Card>
          <CardHeader>
            <CardTitle>New token</CardTitle>
            <CardDescription>Use it as <code className="rounded bg-muted px-1.5 py-0.5">Authorization: Bearer &lt;token&gt;</code> on /api routes.</CardDescription>
          </CardHeader>
          <CardContent className="grid gap-4">
            {new_token && (
              <div className="rounded-md border border-border bg-muted p-4">
                <p className="mb-1 text-sm font-medium">Copy your token now. It won't be shown again.</p>
                <code className="break-all font-mono text-sm">{new_token}</code>
              </div>
            )}
            <form className="flex items-end gap-2" onSubmit={form.send("post", "/account/tokens", { reset: ["name"] })} noValidate>
              <div className="flex-1">
                <Field label="Name" placeholder="CI server" value={form.data.name} onChange={(e) => form.setData("name", e.target.value)} error={form.errors.name} />
              </div>
              <Button disabled={form.processing}>Create</Button>
            </form>
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle>Your tokens</CardTitle>
          </CardHeader>
          <CardContent>
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>Name</TableHead>
                  <TableHead>Last used</TableHead>
                  <TableHead>Created</TableHead>
                  <TableHead className="w-10" />
                </TableRow>
              </TableHeader>
              <TableBody>
                {tokens.length === 0 && (
                  <TableRow>
                    <TableCell colSpan={4} className="text-muted-foreground">No tokens yet.</TableCell>
                  </TableRow>
                )}
                {tokens.map((token) => (
                  <TableRow key={token.id}>
                    <TableCell className="font-medium">{token.name}</TableCell>
                    <TableCell className="text-muted-foreground">{token.last_used_at ?? "Never"}</TableCell>
                    <TableCell className="text-muted-foreground">{token.created_at}</TableCell>
                    <TableCell>
                      <Button variant="ghost" size="icon" aria-label={`Revoke ${token.name}`} disabled={revoke.processing} onClick={() => revoke.delete(`/account/tokens/${token.id}`, { preserveScroll: true })}>
                        <Trash2 className="size-4" />
                      </Button>
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </CardContent>
        </Card>
      </div>
    </AppLayout>
  );
}
