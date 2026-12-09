// Vite for a Rustvel app: `npm run dev` while working (hot reloading), `npm run build` before deploying.
// views/app.html uses `@vite("resources/js/app.js")`, which points at the dev server or the built files.
import fs from "node:fs";
import vue from "@vitejs/plugin-vue";
import { defineConfig } from "vite";

const entries = ["resources/js/app.js"];

function rustvel() {
  const hot = "public/hot";
  return {
    name: "rustvel",
    configureServer(server) {
      server.httpServer?.once("listening", () => {
        const { port } = server.httpServer.address();
        fs.writeFileSync(hot, `http://localhost:${port}`);
      });
      const clean = () => fs.rmSync(hot, { force: true });
      process.on("exit", clean);
      ["SIGINT", "SIGTERM", "SIGHUP"].forEach((signal) => process.on(signal, () => process.exit()));

      // Reload the page when a template changes, or when `rustvel dev` restarts the server.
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
  plugins: [vue(), rustvel()],
  publicDir: false,
  build: {
    outDir: "public/build",
    emptyOutDir: true,
    manifest: true,
    rollupOptions: { input: entries },
  },
  server: { cors: true, strictPort: false },
});
