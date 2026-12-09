# Directory structure

```text
blog/
├── Cargo.toml
├── .env                    # secrets and per-machine settings (not committed)
├── config/                 # app.toml, database.toml, session.toml, cache.toml, queue.toml, mail.toml ...
├── routes/
│   ├── web.rs              # browser routes: sessions, CSRF, flash
│   ├── api.rs              # under /api: tokens, JSON
│   └── console.rs          # runs at start: register jobs and listeners, schedule tasks
├── src/
│   ├── main.rs             # fn main() { blog::app().start() }
│   ├── lib.rs              # pub fn app() -> App
│   ├── controllers/
│   ├── models/
│   ├── requests/           # validated forms
│   ├── middleware/
│   ├── jobs/
│   └── mail/
├── database/
│   ├── migrations/         # one file per change, listed in mod.rs
│   └── seeders/
├── views/                  # Jinja templates: layouts/, auth/, emails/ ...
├── lang/                   # en.toml, fr.toml ...
├── public/                 # served as-is: css/, images, favicon
├── storage/                # sessions, cache, logs, uploaded files
└── tests/
```

The app is a library (`src/lib.rs`) plus a small binary, so tests can build the same `App` the server runs.
