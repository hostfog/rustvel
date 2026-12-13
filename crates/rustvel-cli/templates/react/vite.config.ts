// Vite for a Rustvel app: `rustvel dev` while working (hot reloading), `npm run build` before deploying.
// views/app.html uses `@vite("resources/js/app.tsx")`, which points at the dev server or the built files.
import fs from "node:fs";
import path from "node:path";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vitest/config";

function rustvel(): Plugin {
  const hot = "public/hot";
  return {
    name: "rustvel",
    configureServer(server) {
      server.httpServer?.once("listening", () => {
        const address = server.httpServer?.address();
        if (address && typeof address === "object") fs.writeFileSync(hot, `http://localhost:${address.port}`);
      });
      const clean = () => fs.rmSync(hot, { force: true });
      process.on("exit", clean);
      for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"] as const) process.on(signal, () => process.exit());

      // Reload the page when a template or translation changes, or when `rustvel dev` restarts the server.
      server.watcher.add(["views/**", "lang/**", "storage/framework/restarted"]);
      server.watcher.on("change", (file) => {
        if (/views|lang|restarted/.test(file)) {
          setTimeout(() => server.ws.send({ type: "full-reload" }), file.includes("restarted") ? 1500 : 0);
        }
      });
    },
  };
}

export default defineConfig({
  plugins: [react(), tailwindcss(), rustvel()],
  publicDir: false,
  resolve: { alias: { "@": path.resolve(__dirname, "resources/js") } },
  build: {
    outDir: "public/build",
    emptyOutDir: true,
    manifest: true,
    // Every page is in one file so moving between them is instant; split pages out if the app grows large.
    chunkSizeWarningLimit: 700,
    rollupOptions: { input: ["resources/js/app.tsx"] },
  },
  server: { cors: true, strictPort: false },
  test: {
    environment: "jsdom",
    setupFiles: ["resources/js/__tests__/setup.ts"],
    include: ["resources/js/__tests__/**/*.test.{ts,tsx}"],
  },
});
