import { useQuery } from "@tanstack/react-query";

import { api } from "@/lib/api";
import type { User } from "@/types/generated";

/** Who is signed in, or `null`. Asked once, then kept up to date by the sign in and sign out pages. */
export function useMe() {
  return useQuery({ queryKey: ["me"], queryFn: () => api<{ user: User | null }>("/auth/me"), staleTime: Infinity });
}
