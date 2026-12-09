import { useForm, type InertiaFormProps } from "@inertiajs/react";
import type { z } from "zod";

type Method = "post" | "put" | "patch" | "delete";
type FormValue = string | number | boolean | null | undefined | File | Date;

/**
 * An Inertia form that checks its data with a Zod schema first, so mistakes show up before a request is made.
 * The schemas in `types/generated.ts` come from the Rust request rules (`rustvel types`), so the browser and the
 * server agree. The server still checks everything again.
 *
 *     const form = useValidatedForm(loginSchema, { email: "", password: "" });
 *     <form onSubmit={form.send("post", "/login")}>
 */
export function useValidatedForm<S extends z.ZodTypeAny>(schema: S, initial: z.input<S>) {
  // The schema decides the field names and types; Inertia only needs to know they're form values.
  const form = useForm(initial as Record<string, FormValue>) as unknown as InertiaFormProps<z.input<S>>;

  function send(method: Method, url: string, options: { onSuccess?: () => void; reset?: string[] } = {}) {
    return (event?: { preventDefault(): void }) => {
      event?.preventDefault();
      form.clearErrors();
      const result = schema.safeParse(form.data);
      if (!result.success) {
        const seen = new Set<string>();
        for (const issue of result.error.issues) {
          const field = String(issue.path[0] ?? "");
          if (field && !seen.has(field)) {
            seen.add(field);
            form.setError(field as never, issue.message);
          }
        }
        return;
      }
      form[method](url, {
        preserveScroll: true,
        onSuccess: options.onSuccess,
        // Only the named fields (a password, say) are cleared; the rest stays so a failed submit can be fixed.
        onFinish: () => {
          if (options.reset?.length) form.reset(...(options.reset as never[]));
        },
      });
    };
  }

  return Object.assign(form, { send });
}
