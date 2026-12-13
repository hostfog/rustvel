<div align="center">

# Rustvel

**The batteries-included framework for Rust.**

Routes, controllers, a database layer, sign-in, queues and mail in one framework.
You build fast, safe web apps without wiring everything by hand.

[![CI](https://github.com/hostfog/rustvel/actions/workflows/ci.yml/badge.svg)](https://github.com/hostfog/rustvel/actions/workflows/ci.yml)
![Rust 1.82+](https://img.shields.io/badge/rust-1.82%2B-orange)
![MIT licence](https://img.shields.io/badge/licence-MIT-blue)

```sh
npx create-rustvel-app@latest
```

[Get started](#start) · [Documentation](https://rustvel.com/docs/installation.html) · [rustvel.com](https://rustvel.com)

</div>

---

## A taste

```rust
use rustvel::prelude::*;

pub fn web() {
    route::get("/", home_controller::welcome).name("home");

    route::middleware(auth::authenticate).group(|| {
        route::resource("/posts", PostController);
    });
}

impl Controller for PostController {
    async fn store(&self, req: Request) -> Result {
        let input: StorePost = req.validate().await?;
        let post = Post::create(&input).await?;
        redirect(route("posts.show", post.id)).with("status", "Post saved.")
    }
}
```

## Why Rustvel

- **One binary.** It compiles to a single file with no runtime to install, so deploying is copying it to a server (`rustvel deploy` does that for you).
- **Mistakes caught early.** Routes, models and validation are checked by the compiler. `rustvel types` shares your Rust types and validation rules with TypeScript.
- **Everything included.** Sign-in, two-factor, API tokens, queues, mail, billing, search, WebSockets, an admin panel and a test client come with it.
- **Your choice of front end.** React or Vue with server-side rendering, an API only, or plain server pages with no JavaScript build.
- **Fast.** About 75,000 requests per second on a simple JSON route in our own load test, using about 15 MB of memory. Your numbers will depend on your app and your hardware.

## Start

Pick the package manager you have; each one makes a new app:

```sh
npx create-rustvel-app@latest my-app      # npm
pnpm create rustvel-app my-app            # pnpm
yarn create rustvel-app my-app            # yarn
bun create rustvel-app my-app             # bun
```

Or install the `rustvel` command and make apps with it:

```sh
brew install hostfog/tap/rustvel          # Homebrew (macOS, Linux)
scoop bucket add hostfog https://github.com/hostfog/scoop-bucket
scoop install hostfog/rustvel             # Scoop (Windows)
winget install HostFog.Rustvel            # winget (Windows)
yay -S rustvel-bin                        # AUR (Arch Linux), or paru -S rustvel-bin
cargo binstall rustvel-cli                # cargo-binstall: the prebuilt binary, no compiling
cargo install rustvel-cli                 # cargo, built from crates.io
rustvel new my-app
```

Ready-built binaries for macOS, Linux and Windows (x64 and Arm) are also on each
[GitHub release](https://github.com/hostfog/rustvel/releases). Building your app still needs Rust 1.82+.

Without Node or cargo at hand, the install script sets it up (Rust is still needed):

```sh
curl -fsSL https://raw.githubusercontent.com/hostfog/rustvel/main/install/install.sh | sh        # macOS, Linux
irm https://raw.githubusercontent.com/hostfog/rustvel/main/install/install.ps1 | iex             # Windows PowerShell
```

It asks for the type of app (full stack with React or Vue, API only, or server pages), a database, Docker and git;
`--yes` takes the recommended defaults, `--plain` makes server pages and `--api` a backend only. Then:

```sh
cd my-app
cargo run -- migrate
rustvel serve --watch                     # http://127.0.0.1:8000
```

To use Rustvel as a library in an existing project: `cargo add rustvel`.

You need Rust 1.82 or newer, and Node 20.9 or newer for the React and Vue kits. On Windows, Rust also needs the C++ build tools from Visual Studio Build Tools.

The new app has sign-in, registration, password reset, API tokens, a dashboard, a queued welcome mail and a feature test.

<details>
<summary><b>Everything in 1.0</b></summary>

| Area | What you get |
|---|---|
| Routing | `route::get/post/put/patch/delete`, groups, resource controllers, named URLs, method spoofing, `route:list` |
| Requests | input from forms, JSON and the query string, cookies, IP, validation with 60+ rules and `#[derive(Validate)]` |
| Responses | `view`, `json`, `redirect(..).with(..)`, `back`, error pages, JSON errors for API clients |
| Sessions | file, cookie and memory drivers; flash data; old input; CSRF protection; encrypted cookies |
| Database | SQLite, Postgres and MySQL; query builder; transactions; pagination |
| Models | `#[derive(Model)]`, create/find/save/update/delete, relations, many-to-many |
| Migrations | schema builder, `migrate`, `rollback`, `fresh`, `status`, seeders |
| Auth | sign-in, `authenticate`/`guest_only` middleware, password reset, API tokens, bcrypt |
| Views | Jinja or `@`-shorthand syntax (`@foreach`, `@if`, `@extends`, `{{ $post->title }}`); components and slots, stacks, `@csrf`, `@can`, `@vite` |
| Everyday features | `unique`/`exists` rules, route model binding, hidden fields and `DateTime` fields, API resources, model events, scopes, gates and `can`, email verification, remember me, signed URLs, scheduler time zones, `serve --watch` |
| Eager loading | `load_belongs_to`, `load_has_many`, `load_many_to_many`: one query per relation |
| Soft deletes, factories | `deleted_at` models with `with_trashed`/`restore`; `factory::<Post>().count(10)` and `fake::` data |
| Queues | sync, database, Redis, SQS and Beanstalkd drivers; retries and failed jobs; chains, batches, rate limits; fakes for tests |
| Events | listeners, queued listeners, subscribers |
| Mail | SMTP, Mailgun, Postmark, Resend and SES; Markdown mail; attachments; queued mail |
| Notifications | mail, database (with read/unread), SMS (Twilio, Vonage), Slack and broadcast channels |
| Redis | cache, sessions, queues and broadcasting across servers |
| Files | uploads with `file`/`image`/`mimes` rules; local and S3-compatible disks; temporary links |
| Real time | WebSockets; public, private and presence channels; whispers; `rustvel-channels.js` browser client |
| Authorization | gates, policy classes, `can` middleware, `@can` in views |
| Translations | `__`, plurals with `trans_choice`, TOML and JSON language files |
| Models | casts (encrypted, lists, JSON), appended values, observers |
| Testing | `TestClient`, `acting_as`, `assert_database_has`, fakes, Inertia assertions, browser tests in real Chrome |
| Frontend | Vite with hot reloading (`rustvel dev`); a React + TypeScript + Tailwind kit with server-side rendering, a React single-page kit, a Vue kit, live components in Rust; `rustvel types` shares types and validation rules |
| Sign in | email verification, remember me, two-factor with recovery codes, social sign-in, API tokens, an OAuth 2 server |
| Packages | social sign-in (9 providers and any OAuth 2), Stripe and Paddle billing, search (database, Meilisearch, Algolia, Typesense), an OAuth 2 server, feature flags |
| Tools | Metrics, queue dashboard, request inspector, admin panel |
| Deploying | `rustvel deploy` with rollback, `server:provision` for fresh servers, Docker through `rustvel docker` |
| More | CORS, rate limiting, maintenance mode, file logging, `cache:clear`, `config:show` |
| CLI | `rustvel new [--react [--ssr] / --spa / --vue / --live]`, 31 `make:*` generators, `dev`, `types`, `deploy`, `docker` |

</details>

Every feature is in `docs/` (built to `website/docs/` with `tools/build-docs.py`).

## This repository

```text
crates/
  rustvel           the framework: App, prelude, auth, console, testing
  rustvel-core      config, .env, logging, time
  rustvel-http      requests, responses, sessions, cookies, CSRF
  rustvel-routing   routes, groups, resources, URLs
  rustvel-validate  validation rules
  rustvel-crypto    encryption, signing, hashing
  rustvel-db        query builder, models, migrations
  rustvel-view      templates
  rustvel-cache     cache
  rustvel-redis     the shared Redis connection
  rustvel-storage   local and S3 disks
  rustvel-broadcast WebSockets and broadcasting
  rustvel-events    events
  rustvel-queue     queued jobs
  rustvel-schedule  scheduler
  rustvel-mail      mail and notifications
  rustvel-social    sign in with GitHub, Google and other OAuth providers
  rustvel-billing   Stripe and Paddle billing
  rustvel-search    full-text search
  rustvel-browser   browser tests in Chrome (a dev-dependency)
  rustvel-macros    #[derive(Model)], #[derive(Validate)]
  rustvel-cli       the rustvel command, the starter app and the React kit
examples/
  blog              an app made by `rustvel new`, plus a posts resource
  hello             the smallest app
docs/               the documentation
website/            the home page and the built docs
```

## Tests

```sh
cargo test --workspace
RUSTVEL_TEST_DATABASE_URL=postgres://postgres@127.0.0.1/rustvel_test cargo test -p rustvel-db
RUSTVEL_TEST_DATABASE_URL=mysql://user:pass@127.0.0.1/rustvel_test cargo test -p rustvel-db
RUSTVEL_TEST_REDIS_URL=redis://127.0.0.1:6379/15 cargo test --workspace     # Redis cache, sessions, queues, broadcasting
RUSTVEL_TEST_S3_ENDPOINT=http://127.0.0.1:9000 cargo test -p rustvel-storage # any S3-compatible server
RUSTVEL_TEST_SQS_ENDPOINT=http://127.0.0.1:9324 cargo test -p rustvel-queue   # any SQS-compatible server
```

## Licence

MIT. Made by HostFog Ltd.
