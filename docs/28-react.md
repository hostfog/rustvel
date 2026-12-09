# React, Vue and live starter kits

Pick a front end when you make the app:

| Command | You get |
|---|---|
| `rustvel new shop --react` | React + TypeScript + Tailwind through Inertia: Rust routes, React pages |
| `rustvel new shop --react --ssr` | the same, with pages rendered on the server first (for search engines) |
| `rustvel new shop --spa` | a React single-page app: React Router in the browser, JSON from Rust |
| `rustvel new shop --vue` | Vue pages through Inertia |
| `rustvel new shop --live` | Jinja pages with [live components](live.html), no JavaScript build |

```sh
cd shop
npm install
cargo run -- migrate
rustvel dev            # the server and Vite together, with hot reloading
```

## The React kit

Routes, controllers, validation, sessions and sign-in stay in Rust. A controller returns a page and its props instead
of a view, and there's no API to write:

```rust
pub async fn index() -> Result {
    let posts = Post::query().latest("id").get().await?;
    inertia::render("Posts/Index", json_value!({ "posts": posts }))
}
```

```tsx
// resources/js/Pages/Posts/Index.tsx
export default function Index({ posts }: { posts: Post[] }) {
  return (
    <AppLayout title="Posts">
      {posts.map((post) => <p key={post.id}>{post.title}</p>)}
    </AppLayout>
  );
}
```

**Included:** sign in, register, password reset, email verification, two-factor sign in with recovery codes, a
dashboard with a sidebar, profile, password, API tokens, a users table, billing with Stripe Checkout, dark mode and
toasts.

**The stack:** Vite, TypeScript, Tailwind CSS 4, small shadcn-style components you own (`components/ui`),
TanStack Query for data, Zod for forms, Vitest for tests. Change the colours in `resources/css/app.css` and every
component follows.

**Pages are files.** `Pages/Projects/Index.tsx` is the page `Projects/Index`. `rustvel make:page Projects/Index`
makes one, and a route in `routes/web.rs` shows it. There's no list of pages to keep up to date.

## Forms and shared types

The same rules run in the browser and on the server. Write them once, on the request struct in Rust:

```rust
#[derive(Deserialize, Validate)]
pub struct RegisterRequest {
    #[validate("required|max:100")]
    pub name: String,
    #[validate("required|email|max:255|unique:users,email")]
    pub email: String,
    #[validate("required|min:8|confirmed")]
    pub password: String,
}
```

`rustvel types` writes `resources/js/types/generated.ts`: an interface for each model (without its hidden fields) and
a Zod schema for each request, with the server's own messages.

```tsx
const form = useValidatedForm(registerSchema, { name: "", email: "", password: "", password_confirmation: "" });
<form onSubmit={form.send("post", "/register")}>
  <Field label="Name" value={form.data.name} onChange={(e) => form.setData("name", e.target.value)} error={form.errors.name} />
```

A mistake shows up before a request is made; the server checks everything again, and its messages (a taken email,
say) land on the same fields. Rules that need the database (`unique`, `exists`) stay on the server. Run
`rustvel types` after changing a model or a request, and `rustvel types --check` in CI to catch a stale file.

## Server-side rendering

Without it, the browser gets an empty page and draws it with JavaScript. With it, the first visit is already HTML,
so search engines and slow phones see content straight away. Pages still become interactive and move between each
other without reloading.

```sh
npm run build          # makes public/build and bootstrap/ssr
npm run ssr            # the Node server that draws pages, on port 13714
INERTIA_SSR=true       # in .env
```

`--ssr` turns it on from the start. If the Node server isn't running, pages fall back to the browser: nothing breaks.
What `resources/js/ssr.tsx` draws has to match `app.tsx`, or the browser throws the server's HTML away and starts
over. Code that touches `window` belongs in an effect.

## Two-factor sign in

```rust
let setup = two_factor::enable(user.id).await?;                 // setup.uri is the QR code, setup.secret the typed key
let recovery = two_factor::confirm(user.id, &code).await?;      // Some(8 recovery codes) once the app's code is right

// at sign in, after the password is right
if two_factor::enabled(user.id).await? {
    two_factor::begin(user.id, remember);                       // then send them to the challenge page
}
if let Some(id) = two_factor::attempt(&code).await? {           // an app code or a recovery code
    auth::login_id(id);
}
```

Use `auth::check_credentials` instead of `auth::attempt` when a second step follows: it checks the password
without signing anyone in. Secrets are stored encrypted, recovery codes hashed and used once. The users table needs
`two_factor_secret`, `two_factor_recovery_codes` and `two_factor_confirmed_at`; new apps have them.

## The single-page app

`--spa` has no Inertia. The front end is React Router and TanStack Query, and Rust answers with JSON.

- Every page of the app is the same HTML shell: `routes/web.rs` lists the paths (`PAGES`) so opening or reloading
  one works. Add a path there when you add a page to `resources/js/router.tsx`. Anything else is a real 404.
- Sessions and CSRF work as for any web route: the browser keeps the session cookie, and the app sends the
  `XSRF-TOKEN` cookie back as a header.
- `/auth/*` and `/data/*` are the endpoints (`src/controllers/spa_controller.rs`): sign in, register, sign out,
  who am I, and API tokens as an example of reading and changing data.

Choose Inertia when most of the app is pages (forms, lists, settings): it's less code, and server-side rendering
works. Choose the SPA when the front end is an app of its own (a dashboard, an editor), or when other clients will
use the same JSON.

## Vue and live components

`--vue` is the earlier kit with Vue pages (`resources/js/Pages/*.vue`, `@inertiajs/vue3`); `inertia::render` and the
tests are the same. `--live` keeps Jinja pages and adds [live components](live.html): interactive parts written in
Rust, with no JavaScript build at all.

## Testing pages

```rust
app.get("/dashboard").await
    .assert_inertia("Dashboard")
    .assert_prop("user.name", json!("Ann"));
```

```sh
npm test               # Vitest: components and the generated schemas
npm run check          # the TypeScript compiler
```

Browser tests in real Chrome are in [Testing](testing-console.html).
