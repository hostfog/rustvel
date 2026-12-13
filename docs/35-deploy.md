# Deploying with rustvel deploy

`rustvel deploy` builds the app, copies it to a Linux server over SSH, migrates, switches to the new release and
restarts. It needs `ssh` and `rsync` on your machine and an SSH key the server accepts.

```sh
rustvel deploy:setup        # writes deploy.toml, and deploy/ with systemd and Caddy files
rustvel deploy              # build, upload, migrate, go live, restart
rustvel deploy --dry-run    # show the steps without running them
rustvel deploy:rollback     # back to the release before
```

## deploy.toml

```toml
host = "203.0.113.10"
user = "deploy"
path = "/home/deploy/blog"
restart = "sudo systemctl restart blog"
# port = 22
# keep = 5                                  # releases kept on the server
# binary = "blog"                           # the crate name by default
# target = "x86_64-unknown-linux-gnu"       # when your machine isn't the server's platform
# assets = true                             # run npm run build when there's a package.json
# migrate = true
```

## On the server

```
/home/deploy/blog
├── current -> releases/20261130204512
├── releases/
│   ├── 20261130204512/   the binary, views, public, lang, config
│   └── 20261129171003/
└── shared/
    ├── .env              linked into every release
    └── storage/          linked into every release
```

The switch to a new release is a single rename, so requests never see half a deploy.

## First time

1. Make a `deploy` user, and copy your SSH key to it.
2. `rustvel deploy:setup`, then edit `deploy.toml`.
3. Copy `deploy/app.service` (and `deploy/worker.service` for queues) to `/etc/systemd/system/` and enable them.
4. Put the app's `.env` in `<path>/shared/.env` (with `APP_ENV=production` and a new `APP_KEY`).
5. `rustvel deploy`.

`deploy/Caddyfile` puts HTTPS in front of the app. On servers run by a hosting panel, set `restart` to whatever
restarts the app there, and point the panel's site at `127.0.0.1` on the app's port.

## Setting up a server

`rustvel server:provision` turns a fresh Ubuntu or Debian server into one ready for `rustvel deploy`, over SSH as
root. It installs Caddy (HTTPS), the database, Redis, fail2ban and the firewall; makes the deploy user (with your
SSH key, and permission to restart the app only); writes `shared/.env` with a new `APP_KEY` and the database
password; and adds systemd services for the app and its queue worker.

```toml
# deploy.toml
[server]
domain = "shop.example.com"     # Caddy gets the HTTPS certificate
database = "postgres"           # postgres, mysql or none (SQLite)
redis = true
worker = true
```

```sh
rustvel server:provision --dry-run    # print the script
rustvel server:provision
rustvel deploy
```

It's safe to run again: what's already there is kept.
