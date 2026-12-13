import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { LogOut, Trash2 } from "lucide-react";

import { Field } from "@/components/field";
import { ThemeToggle } from "@/components/theme-toggle";
import { toast } from "@/components/toaster";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { api } from "@/lib/api";
import { useApiForm } from "@/lib/forms";
import { createTokenSchema, type User } from "@/types/generated";

interface Token {
  id: number;
  name: string;
  last_used_at: string | null;
  created_at: string | null;
}

/** The signed-in page: who you are, and an example of reading and changing data through the JSON API. */
export default function Dashboard({ user }: { user: User }) {
  const queryClient = useQueryClient();
  const tokens = useQuery({ queryKey: ["tokens"], queryFn: () => api<{ data: Token[] }>("/data/tokens") });

  const create = useApiForm(createTokenSchema, { name: "" }, async (data, form) => {
    const { token } = await api<{ token: string }>("/data/tokens", { method: "POST", body: data });
    await queryClient.invalidateQueries({ queryKey: ["tokens"] });
    toast.success(`Copy your token now, it won't be shown again: ${token}`);
    form.reset();
  });

  const revoke = useMutation({
    mutationFn: (id: number) => api(`/data/tokens/${id}`, { method: "DELETE" }),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["tokens"] }),
  });

  const signOut = useMutation({
    mutationFn: () => api("/auth/logout", { method: "POST" }),
    onSuccess: () => {
      queryClient.setQueryData(["me"], { user: null });
      queryClient.removeQueries({ queryKey: ["tokens"] });
    },
  });

  return (
    <div className="mx-auto max-w-3xl px-4 py-8">
      <header className="mb-8 flex items-center justify-between">
        <div>
          <h1 className="text-2xl font-bold tracking-tight">Dashboard</h1>
          <p className="text-sm text-muted-foreground">
            {user.name} · {user.email}
          </p>
        </div>
        <div className="flex items-center gap-2">
          <ThemeToggle />
          <Button variant="outline" size="sm" onClick={() => signOut.mutate()} disabled={signOut.isPending}>
            <LogOut className="size-4" /> Sign out
          </Button>
        </div>
      </header>

      <Card>
        <CardHeader>
          <CardTitle>API tokens</CardTitle>
          <CardDescription>Use one as <code className="rounded bg-muted px-1.5 py-0.5">Authorization: Bearer &lt;token&gt;</code> on /api routes.</CardDescription>
        </CardHeader>
        <CardContent className="grid gap-6">
          <form className="flex items-end gap-2" onSubmit={create.onSubmit} noValidate>
            <div className="flex-1">
              <Field label="New token" placeholder="CI server" value={create.data.name} onChange={(e) => create.set("name", e.target.value)} error={create.errors.name} />
            </div>
            <Button disabled={create.processing}>Create</Button>
          </form>
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Name</TableHead>
                <TableHead>Last used</TableHead>
                <TableHead className="w-10" />
              </TableRow>
            </TableHeader>
            <TableBody>
              {tokens.data?.data.length === 0 && (
                <TableRow>
                  <TableCell colSpan={3} className="text-muted-foreground">No tokens yet.</TableCell>
                </TableRow>
              )}
              {tokens.data?.data.map((token) => (
                <TableRow key={token.id}>
                  <TableCell className="font-medium">{token.name}</TableCell>
                  <TableCell className="text-muted-foreground">{token.last_used_at ?? "Never"}</TableCell>
                  <TableCell>
                    <Button variant="ghost" size="icon" aria-label={`Revoke ${token.name}`} onClick={() => revoke.mutate(token.id)}>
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
  );
}
