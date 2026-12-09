import type { User } from "./generated";

/** What every page gets from `inertia::share` and the framework. */
export interface SharedProps extends Record<string, unknown> {
  appName: string;
  auth: { user: { id: number } | null };
  flash: { status: string | null };
  errors: Record<string, string>;
  /** The signed-in user, on pages for signed-in people. */
  user?: User;
}
