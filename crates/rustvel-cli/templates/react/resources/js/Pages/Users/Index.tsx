import { Head } from "@inertiajs/react";
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { ChevronDown, ChevronLeft, ChevronRight, ChevronUp } from "lucide-react";
import { useEffect, useState } from "react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import AppLayout from "@/layouts/app-layout";
import { api } from "@/lib/api";
import type { User } from "@/types/generated";

interface Paged {
  data: User[];
  meta: { current_page: number; last_page: number; per_page: number; total: number };
}

type Sort = "id" | "name" | "email" | "created_at";

const columns: { key: Sort; label: string }[] = [
  { key: "name", label: "Name" },
  { key: "email", label: "Email" },
  { key: "created_at", label: "Joined" },
];

/** A data table: search, sort and pages, fetched from /data/users with TanStack Query. */
export default function UsersIndex() {
  const [search, setSearch] = useState("");
  const [typed, setTyped] = useState("");
  const [sort, setSort] = useState<Sort>("id");
  const [direction, setDirection] = useState<"asc" | "desc">("asc");
  const [page, setPage] = useState(1);

  // Wait for a pause in typing before asking the server.
  useEffect(() => {
    const timer = setTimeout(() => {
      setSearch(typed);
      setPage(1);
    }, 250);
    return () => clearTimeout(timer);
  }, [typed]);

  const { data, isPending, isError, isFetching } = useQuery({
    queryKey: ["users", { search, sort, direction, page }],
    queryFn: () => api<Paged>(`/data/users?${new URLSearchParams({ search, sort, direction, page: String(page) })}`),
    placeholderData: keepPreviousData,
  });

  function sortBy(key: Sort) {
    if (key === sort) setDirection(direction === "asc" ? "desc" : "asc");
    else {
      setSort(key);
      setDirection("asc");
    }
    setPage(1);
  }

  return (
    <AppLayout title="Users">
      <Head title="Users" />
      <div className="mb-4 flex items-center justify-between gap-3">
        <Input className="max-w-xs" placeholder="Search name or email" value={typed} onChange={(e) => setTyped(e.target.value)} aria-label="Search users" />
        <span className="text-sm text-muted-foreground">{isFetching ? "Loading…" : data ? `${data.meta.total} users` : ""}</span>
      </div>
      <Card>
        <CardContent className="p-2">
          <Table>
            <TableHeader>
              <TableRow>
                {columns.map(({ key, label }) => (
                  <TableHead key={key}>
                    <button className="inline-flex items-center gap-1 hover:text-foreground" onClick={() => sortBy(key)}>
                      {label}
                      {sort === key && (direction === "asc" ? <ChevronUp className="size-3" /> : <ChevronDown className="size-3" />)}
                    </button>
                  </TableHead>
                ))}
                <TableHead>Status</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {isPending && (
                <TableRow>
                  <TableCell colSpan={4} className="text-muted-foreground">Loading…</TableCell>
                </TableRow>
              )}
              {isError && (
                <TableRow>
                  <TableCell colSpan={4} className="text-destructive">The list couldn't be loaded.</TableCell>
                </TableRow>
              )}
              {data?.data.length === 0 && (
                <TableRow>
                  <TableCell colSpan={4} className="text-muted-foreground">Nobody matches.</TableCell>
                </TableRow>
              )}
              {data?.data.map((user) => (
                <TableRow key={user.id}>
                  <TableCell className="font-medium">{user.name}</TableCell>
                  <TableCell>{user.email}</TableCell>
                  <TableCell className="text-muted-foreground">{user.created_at?.slice(0, 10)}</TableCell>
                  <TableCell>{user.email_verified_at ? <Badge variant="success">Verified</Badge> : <Badge variant="warning">Not verified</Badge>}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </CardContent>
      </Card>
      {data && (
        <div className="mt-4 flex items-center justify-end gap-2 text-sm">
          <span className="text-muted-foreground">
            Page {data.meta.current_page} of {data.meta.last_page}
          </span>
          <Button variant="outline" size="icon" aria-label="Previous page" disabled={page <= 1} onClick={() => setPage(page - 1)}>
            <ChevronLeft className="size-4" />
          </Button>
          <Button variant="outline" size="icon" aria-label="Next page" disabled={page >= data.meta.last_page} onClick={() => setPage(page + 1)}>
            <ChevronRight className="size-4" />
          </Button>
        </div>
      )}
    </AppLayout>
  );
}
