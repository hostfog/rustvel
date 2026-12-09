// The server-side rendering server: `npm run build`, then `npm run ssr`, and set INERTIA_SSR=true.
// What it draws has to match app.tsx exactly, or the browser throws the server's HTML away and starts over.
import { createInertiaApp } from "@inertiajs/react";
import createServer from "@inertiajs/react/server";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import ReactDOMServer from "react-dom/server";

import { Toaster } from "@/components/toaster";
import { resolvePage } from "@/lib/pages";

createServer(
  (page) =>
    createInertiaApp({
      page,
      render: ReactDOMServer.renderToString,
      resolve: resolvePage,
      setup: ({ App, props }) => (
        <QueryClientProvider client={new QueryClient()}>
          <App {...props} />
          <Toaster />
        </QueryClientProvider>
      ),
    }),
  { port: Number(process.env.INERTIA_SSR_PORT ?? 13714) },
);
