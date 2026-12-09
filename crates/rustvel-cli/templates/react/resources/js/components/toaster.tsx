import { useEffect, useSyncExternalStore } from "react";

type Toast = { id: number; message: string; kind: "success" | "error" };

let toasts: Toast[] = [];
let next = 1;
const listeners = new Set<() => void>();

function emit() {
  for (const listener of listeners) listener();
}

function add(kind: Toast["kind"], message: string) {
  const id = next++;
  toasts = [...toasts, { id, message, kind }];
  emit();
  setTimeout(() => {
    toasts = toasts.filter((t) => t.id !== id);
    emit();
  }, 4000);
}

/** Small messages in the corner: `toast.success("Saved.")`. */
export const toast = {
  success: (message: string) => add("success", message),
  error: (message: string) => add("error", message),
};

const subscribe = (listener: () => void) => {
  listeners.add(listener);
  return () => void listeners.delete(listener);
};

export function Toaster() {
  const items = useSyncExternalStore(subscribe, () => toasts, () => toasts);
  return (
    <div aria-live="polite" className="pointer-events-none fixed right-4 bottom-4 z-50 flex flex-col gap-2">
      {items.map((t) => (
        <div
          key={t.id}
          role="status"
          className={`pointer-events-auto rounded-md border px-4 py-2.5 text-sm shadow-md ${
            t.kind === "error" ? "border-destructive/40 bg-card text-destructive" : "border-border bg-card"
          }`}
        >
          {t.message}
        </div>
      ))}
    </div>
  );
}

/** Shows the status the server flashed (`.with("status", "Saved.")`) as a toast. */
export function useFlashToast(status: string | null | undefined) {
  useEffect(() => {
    if (status) toast.success(status);
  }, [status]);
}
