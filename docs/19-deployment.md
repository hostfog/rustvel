# Deployment

A Rustvel app is one binary plus its `config/`, `views/`, `lang/` and `public/` folders.

```sh
cargo build --release
# copy target/release/blog, config/, views/, lang/, public/ and storage/ to the server
```

On the server, in the app's folder:

```sh
cp .env.example .env          # then set APP_ENV=production, APP_DEBUG=false, APP_URL, DATABASE_URL, mail
./blog key:generate
./blog migrate
./blog serve                  # or run it under systemd, below
```

Set `RUSTVEL_BASE=/var/www/blog` if the binary runs from another folder.

## systemd

```ini
[Unit]
Description=Blog
After=network.target

[Service]
WorkingDirectory=/var/www/blog
ExecStart=/var/www/blog/blog serve
Restart=always
User=www-data

[Install]
WantedBy=multi-user.target
```

Run `./blog queue:work` as a second service when the queue uses the database, and add the scheduler's cron line (see Scheduling).

## Behind nginx

```nginx
server {
    server_name blog.example.com;
    location / {
        proxy_pass http://127.0.0.1:8000;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }
}
```

With a proxy in front, set `app.trust_proxy = true` so `req.ip()` and rate limits see the real client, and `session.secure = true` once the site is HTTPS. Hfog Panel can run the app the same way: add the site, point it at port 8000, and add the services above.

## Before going live: `doctor`

```sh
./blog doctor                 # checks the settings for the app's environment
./blog doctor --env production
```

It looks for what goes wrong in production and exits with an error on a problem, so scripts can stop on it.
`rustvel deploy` runs it on the server, after migrating and before switching over; set `doctor = false` in
`deploy.toml` to skip it.

| Problem (stops a deploy)                     | Warning (worth a look)                         |
|----------------------------------------------|------------------------------------------------|
| No `APP_KEY`, or a malformed one             | `APP_URL` isn't HTTPS                          |
| `APP_DEBUG=true` in production               | `QUEUE_DRIVER=sync`                            |
| `session.secure = false` in production       | `MAIL_MAILER=log`: no emails are sent          |
| CORS `"*"` with credentials                  | `CACHE_STORE=memory`: limits aren't shared     |
| `SESSION_DRIVER=memory` in production        | Migrations that haven't run                    |
| `storage/` isn't writable                    |                                                |
| The database can't be reached                |                                                |

## What every app does in production

These are on without any setup.

- **Security headers** on every response: `X-Content-Type-Options: nosniff`, `X-Frame-Options: SAMEORIGIN` and
  `Referrer-Policy: strict-origin-when-cross-origin`, plus `Strict-Transport-Security` in production when `APP_URL`
  is HTTPS. A header a handler sets itself wins. `app.security_headers = false` turns them off.
- **Compression**: text answers (HTML, JSON, CSS, JS) are sent gzip- or brotli-compressed to browsers that accept it.
  `app.compression = false` leaves it to a proxy in front.
- **Asset caching**: Vite's built files (`/build/assets/...`, named by their contents) are cached by browsers for a
  year; other files in `public/` for an hour. Pages aren't cached.
- **Health check**: `GET /up` answers `{"status":"ok","database":"ok"}`, or 503 when the database can't be reached.
  Point load balancers and uptime monitors at it. A route of your own at `/up` replaces it.
- **Panics**: a handler that panics answers 500 and is logged; the server keeps serving.
- **Graceful shutdown**: on Ctrl+C or SIGTERM (systemd, Docker and `rustvel deploy` restarts) the server finishes the
  requests in flight, `queue:work` finishes the job in hand, then they exit.
- **Cookies** are `Secure` in production.

## Checklist

- `APP_ENV=production`, `APP_DEBUG=false`, a real `APP_KEY` and an `https://` `APP_URL`. `doctor` checks these.
- `app.trust_proxy = true` behind nginx, Caddy or Hfog Panel, so rate limits and logs see the real client.
- `QUEUE_DRIVER=database` (or `redis`) with `queue:work` running as a service, and the scheduler's cron line.
- A mailer that sends (`smtp`, `postmark`, `ses`...), so password resets arrive.
- The file or Redis cache store, so rate limits hold across processes.
- `log.channel = "file"` or a log collector reading stderr.
- Backups of the database and `storage/app`.
- An uptime monitor on `/up`.
