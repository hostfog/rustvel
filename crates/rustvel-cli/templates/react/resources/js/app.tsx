import "../css/app.css";

import { createInertiaApp } from "@inertiajs/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createRoot, hydrateRoot } from "react-dom/client";

import { Toaster } from "@/components/toaster";
import { resolvePage } from "@/lib/pages";

const queryClient = new QueryClient({ defaultOptions: { queries: { staleTime: 30_000, retry: 1 } } });

createInertiaApp({
  title: (title) => (title ? `${title} · ${document.title.split(" · ").pop()}` : document.title),
  resolve: resolvePage,
  setup({ el, App, props }) {
    const app = (
      <QueryClientProvider client={queryClient}>
        <App {...props} />
        <Toaster />
      </QueryClientProvider>
    );
    // A page that came with server-rendered HTML is hydrated; otherwise it's drawn from scratch.
    if (el.hasChildNodes()) hydrateRoot(el, app);
    else createRoot(el).render(app);
  },
  progress: { color: "#ea5420" },
});
