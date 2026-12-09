# Configuration

Every file in `config/` is a section: `config/app.toml` is `app`, so `name = "Blog"` there is read as `config::<String>("app.name")`.

```rust
let name: String = config("app.name");
let port: u16 = config("app.port");
let debug = rustvel::core::config::get_or("app.debug", false);
```

`config()` returns the type's default when a key is missing; `rustvel::core::config::get` returns an `Option`.

## Environment values

`.env` is read first. Config values can name an environment variable, with a default after the colon:

```toml
name = "${APP_NAME:Blog}"
port = "${APP_PORT:8000}"      # read as the number 8000
debug = "${APP_DEBUG:false}"   # read as a boolean
```

Keep secrets (`APP_KEY`, database passwords, mail passwords) in `.env`, never in `config/`.

## The app key

`APP_KEY` encrypts sessions and cookies and signs values. `rustvel key:generate` writes a new one to `.env`. The server refuses to start without one. Changing it signs everyone out.

## Settings the framework reads

| Key | Default | What it does |
|---|---|---|
| `app.name` | `Rustvel` | Shown in views and mail |
| `app.debug` | `false` | Shows error details on error pages. Never on in production |
| `app.url` | | Used to build full links (`url()`, reset mails) |
| `app.host`, `app.port` | `127.0.0.1`, `8000` | Where `serve` listens |
| `app.locale`, `app.fallback_locale` | `en` | Translations |
| `app.timezone` | `UTC` | The scheduler's clock (`Europe/London`...) |
| `app.trust_proxy` | `false` | Read the client IP from `X-Forwarded-For` |
| `app.body_limit` | 10 MB | Largest request body, uploads included |
| `log.channel` | `stderr` | `file` writes to `storage/logs/rustvel.log` |
| `hashing.rounds` | `12` | bcrypt cost |
| `auth.reset_minutes` | `60` | How long a password reset link works |
