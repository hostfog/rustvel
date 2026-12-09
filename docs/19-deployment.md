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

## Checklist

- `APP_DEBUG=false` and a real `APP_KEY`.
- `session.secure = true` on HTTPS.
- The file cache store (or one process only) so rate limits hold.
- `log.channel = "file"` or a log collector reading stderr.
- Backups of the database and `storage/app`.
