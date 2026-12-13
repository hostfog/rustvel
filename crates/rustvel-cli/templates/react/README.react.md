## React

The pages are React components in `resources/js/Pages`, written in TypeScript with Tailwind and small shadcn-style
components, and served through Inertia: routes, controllers, validation and sign-in stay in Rust, and a controller
returns `inertia::render("Account/Profile", props)` instead of a view.

```sh
npm install
rustvel dev            # the server and Vite together, with hot reloading
npm run build          # before deploying
npm test               # Vitest
rustvel types          # after changing a model or a request in Rust: refreshes resources/js/types/generated.ts
```

What's included: sign in, register, password reset, email verification, two-factor sign in with recovery codes,
a dashboard with a sidebar, profile, password, API tokens, a users table (TanStack Query), billing with Stripe
Checkout, dark mode and toasts.

**Pages are files.** `Pages/Projects/Index.tsx` is the page `Projects/Index`; `rustvel make:page Projects/Index`
makes one, and a route in `routes/web.rs` shows it.

**Server-side rendering** (for search engines): `npm run build && npm run ssr`, then `INERTIA_SSR=true`.
Make new apps with `--ssr` to have it on from the start.
