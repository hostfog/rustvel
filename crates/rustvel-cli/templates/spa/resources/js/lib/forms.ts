import { useState, type FormEvent } from "react";
import type { z } from "zod";

import { ApiError } from "@/lib/api";

/**
 * A form for the JSON API: checks the data with a Zod schema first (from `types/generated.ts`, made from the Rust
 * request rules by `rustvel types`), then calls `submit`. The server's own validation messages land on the fields.
 * `submit` can call `form.reset()` to clear the inputs after a success.
 *
 *     const form = useApiForm(loginSchema, { email: "", password: "" }, (data) => api("/auth/login", { method: "POST", body: data }));
 *     <form onSubmit={form.onSubmit}>
 */
export function useApiForm<S extends z.ZodTypeAny>(
  schema: S,
  initial: z.input<S>,
  submit: (data: z.output<S>, form: { reset(): void }) => Promise<unknown>,
) {
  const [data, setData] = useState<z.input<S>>(initial);
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [processing, setProcessing] = useState(false);

  async function onSubmit(event?: FormEvent) {
    event?.preventDefault();
    const result = schema.safeParse(data);
    if (!result.success) {
      const first: Record<string, string> = {};
      for (const issue of result.error.issues) first[String(issue.path[0])] ??= issue.message;
      setErrors(first);
      return;
    }
    setErrors({});
    setProcessing(true);
    try {
      await submit(result.data, { reset: () => setData(initial) });
    } catch (error) {
      if (error instanceof ApiError && error.status === 422) {
        setErrors(Object.fromEntries(Object.entries(error.errors).map(([field, messages]) => [field, messages[0]])));
      } else {
        setErrors({ form: error instanceof Error ? error.message : "Something went wrong." });
      }
    } finally {
      setProcessing(false);
    }
  }

  return { data, errors, processing, onSubmit, set: (key: keyof z.input<S>, value: unknown) => setData((d) => ({ ...d, [key]: value })) };
}
