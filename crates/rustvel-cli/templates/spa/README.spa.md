## React single-page app

The front end is a React app with React Router, TanStack Query and Tailwind (`resources/js`), and the back end is
JSON: sessions and the CSRF check work as for any web route, and `/auth/*` and `/data/*` are the endpoints
(`src/controllers/spa_controller.rs`). Every page is the same HTML shell; the browser's router picks the page.

```sh
npm install
rustvel dev          # the server and Vite together, with hot reloading
npm run build        # before deploying
npm test
rustvel types        # after changing a model or a request: refreshes resources/js/types/generated.ts
```

When you add a page to `resources/js/router.tsx`, add its path to `PAGES` in `routes/web.rs`, so opening or
reloading it works.

Want pages rendered by the server for search engines, or pages as files? That's the Inertia kit: `rustvel new app --react`.
