# Changelog

## 1.0.0 (13 Dec 2026)

- Install with any package manager: `npx`/`pnpm`/`yarn`/`bun create rustvel-app`, `cargo install rustvel-cli`, or the
  install scripts. The installers take the CLI from crates.io (GitHub as a fallback) and update an older one.
- Releases publish every crate safely: dependencies first, already-published versions skipped, and crates.io's limit on
  new crates waited out. Each GitHub release carries a source zip with its checksum.
- Ready-built `rustvel` binaries for macOS, Linux (static) and Windows, on x64 and Arm, attached to every GitHub
  release with a `SHA256SUMS` file. Install them with Homebrew (`brew install hostfog/tap/rustvel`), Scoop, winget
  (`winget install HostFog.Rustvel`), the AUR (`rustvel-bin`) or `cargo binstall rustvel-cli`; one tag push
  publishes to all of them.

- Production defaults in every app: security headers (HSTS in production over HTTPS), gzip/brotli compression, a year's
  caching for Vite's built files, `GET /up` health checks (503 when the database is down), and a 500 instead of a
  dropped connection when a handler panics. `app.security_headers` and `app.compression` turn them off.
- Graceful shutdown on SIGTERM as well as Ctrl+C; `queue:work` finishes the job in hand before stopping instead of
  abandoning it.
- `doctor`: checks the settings before going live and fails on problems (debug on, no key, insecure cookies, open CORS
  with credentials, a database it can't reach). `rustvel deploy` runs it on the server before switching over.
- New apps open on a short, centred start page in the style of a fresh Next.js app, in every kit.
- Fixed 38 bugs, among them 2FA code replay, OAuth approval hijacking, CORS credentials with `"*"`, stored XSS through
  upload extensions, cookie attribute injection and `X-Forwarded-For` spoofing.

- Database library updated to sqlx 0.9: removes the `rsa` and `libsqlite3-sys` advisories. Tested on SQLite, Postgres and MySQL (MariaDB 10.11).
- New apps ship with CORS closed (`allowed_origins = []`); list the sites that may call `/api`.
- Security: a sign-in can no longer redirect off the site (`//evil.com`); a 2FA app code works once; session cookies are `Secure` by default in production; updated `serde_json` (3 advisories) and yanked `serde` and `pin-project-lite`.
- Fixed a race that could give two threads different random keys when no `APP_KEY` was loaded.
- Renamed to Rustvel's own vocabulary: `rustvel::billing`, `social`, `search`, `oauth`, `metrics`; `rustvel docker` (was sail); `live:*` attributes; `rustvel-channels.js`; `SEARCH_DRIVER`.
- `rustvel new` is interactive: choose frontend, database, SSR, Docker and git with arrow keys, or pass flags, or `--yes` for defaults. Answers are remembered.
- `npx create-rustvel-app`, `install/install.sh` and `install/install.ps1` one-line installers.
- `rustvel new --api`: an API-only app (register, tokens, user, logout; no pages, no Node).
- `rustvel link [path]` points an app at a Rustvel checkout; `RUSTVEL_PATH` is honoured; Windows paths work.
- `rustvel --version`.

- Validation: rules, `#[derive(Validate)]`, custom messages, form strings turned into numbers and booleans.
- Sessions (file, cookie, memory), flash data, old input, CSRF protection, encrypted cookies, `APP_KEY`.
- Database: SQLite, Postgres and MySQL; query builder; transactions; pagination; models with relations; migrations
  and seeders. The database tests pass on all three.
- Auth: sign-in, password reset, API tokens, `authenticate` and `guest_only` middleware.
- Views with Jinja templates; cache; events; queues with retries; scheduler; mail and notifications.
- Rate limiting, file storage, translations, maintenance mode, file logging, `TestClient`.
- The `rustvel` command: `new` (a full starter app) and `make:*` generators.
- Redis drivers for the cache, sessions, queues and broadcasting.
- S3-compatible storage disks with temporary links; async disk API.
- WebSockets and broadcasting with public and private channels.
- Eager loading, soft deletes, model factories and fake data.
- File uploads with `file`, `image`, `mimes`, `mimetypes` and size rules.
- CORS.
- `unique` and `exists` validation rules (validation is now `async`: `req.validate().await?`).
- Route model binding (`req.model::<Post>()`), hidden fields and `public()`, `DateTime` model fields, scopes.
- API resources, model events, gates and the `can` middleware, signed URLs.
- Email verification and "remember me" in auth and the starter app.
- Scheduler time zones; `rustvel serve --watch`; `make:resource`.
- Views: components with slots (`<x-alert>`, `<x-slot:title>`), stacks, and shorthand `@csrf`, `@method`, `@can`,
  `@auth`, `@guest`, `@error`, `@push`, `@stack` and `@vite`.
- Policy classes, with `gate::authorize("update", &post)` and `@can("update-post", post)`.
- Queues: job chains, batches, rate-limited jobs, the SQS driver, `queue:clear`, `queue:size`, `queue:batches`.
- Events: queued listeners and subscribers.
- Mail: Mailgun, Postmark and SES drivers, Markdown mail, attachments, queued mail.
- Notifications: SMS (Twilio, Vonage), Slack and broadcast channels; read and unread.
- Broadcasting: presence channels, whispers, and the `rustvel-channels.js` browser client.
- Translations: `trans_choice` plurals and JSON language files.
- Testing: mail, queue and event fakes, `acting_as`, `assert_database_has`/`missing`/`count`, Inertia assertions.
- CLI: `make:event`, `make:listener`, `make:policy`, `make:notification`, `make:command`, `make:factory`,
  `make:component`; `cache:clear`, `config:show`, `env`, `search:import`; `rustvel dev`.
- Vite: the `@vite` helper, a Vite setup in new apps, hot reloading.
- Social sign-in (`rustvel-social`), Stripe billing (`rustvel-billing`) and search (`rustvel-search`).
- The queue dashboard, the request inspector and the admin panel.
- The React starter kit through Inertia: `rustvel new app --react`.
- `rustvel deploy`, `deploy:setup` and `deploy:rollback`.
- Control-flow shorthand in views: `@foreach`, `@forelse`, `@if`, `@unless`, `@isset`, `@extends`, `@section`,
  `@yield`, `@include`, `@json`, `@checked` and friends, `{{ $post->title }}` and `{!! !!}`.
- Model casts (`casts::encrypted`, `encrypted_option`, `comma_list`), appended values and `make:observer`.
- Custom validation rules with `validate::rule`.
- Feature flags (`feature::define`, `@feature`, `feature::ensure`).
- An OAuth 2 server (`App::oauth()`): authorization codes with PKCE, refresh tokens, client credentials, scopes.
- Live components (`live::Component`, `rustvel-live.js`) and `rustvel new app --live`.
- The Vue starter kit: `rustvel new app --vue`.
- Metrics (`App::metrics()`); a bigger queue dashboard, inspector and admin panel (filters, actions, bulk delete,
  CSV export, image fields, metrics).
- Browser tests in real Chrome with `rustvel-browser`, and `TestServer`.
- Resend mail and the Beanstalkd queue driver; Paddle billing; Algolia and Typesense search; Facebook, X,
  LinkedIn, Microsoft, GitLab, Bitbucket and Slack sign-in, with PKCE.
- 14 more generators (31 in all), `oauth:client`, `oauth:purge`.
- `rustvel server:provision` and `rustvel docker` (Docker).
- The React kit is now TypeScript + Tailwind with small shadcn-style components, TanStack Query and Zod, and has
  two-factor sign in, a dashboard, profile, password, API tokens, a users table and billing pages.
- `rustvel types`: TypeScript interfaces for models and Zod schemas for requests, from the Rust rules.
- Server-side rendering for Inertia (`inertia.ssr`, `rustvel new app --react --ssr`).
- `rustvel new app --spa`: a React single-page kit with JSON endpoints.
- Two-factor sign in (`two_factor::*`, `crypto::totp`), `auth::check_credentials`, `auth::tokens`, `auth::revoke_token`.
- Fixed: the `XSRF-TOKEN` cookie went stale after signing out, so a script's next POST failed with 419.
- Config can be set again in tests; the app's files no longer replace a config a test set first.
- Documentation and website.

## 0.1.0 (30 Nov 2026)

- Routing, resource controllers, middleware, config, error pages, `serve` and `route:list`.
