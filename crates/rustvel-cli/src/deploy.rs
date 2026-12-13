//! `rustvel deploy`: build here, copy to a server over SSH, migrate, switch, restart.
//!
//! `deploy.toml` in the app:
//!
//! ```toml
//! host = "203.0.113.10"
//! user = "deploy"
//! path = "/home/deploy/blog"
//! restart = "sudo systemctl restart blog"
//! # port = 22, keep = 5, binary = "blog", target = "x86_64-unknown-linux-gnu", assets = true
//! ```
//!
//! `rustvel server:provision` sets up a fresh Ubuntu or Debian server first: the deploy user, Caddy with HTTPS, the
//! database, Redis, systemd services and the firewall.
//!
//! On the server each deploy is a folder in `releases/`; `current` points at the live one, and `shared/` holds
//! what outlives releases: `.env` and `storage/`. It works with any Linux server you can reach over SSH, panel
//! managed ones included: point `restart` at whatever restarts the app there.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub(crate) struct Config {
    host: String,
    user: String,
    path: String,
    #[serde(default = "default_port")]
    port: u16,
    #[serde(default = "default_keep")]
    keep: usize,
    binary: Option<String>,
    target: Option<String>,
    restart: Option<String>,
    #[serde(default = "default_true")]
    assets: bool,
    #[serde(default = "default_true")]
    migrate: bool,
    /// Runs `doctor` on the server against its own `.env` before going live; a problem stops the deploy.
    #[serde(default = "default_true")]
    doctor: bool,
    #[serde(default)]
    server: Server,
}

/// What `server:provision` installs: `[server]` in deploy.toml.
#[derive(Debug, Deserialize)]
pub(crate) struct Server {
    /// The site's domain, for HTTPS through Caddy. Empty serves plain HTTP on the server's address.
    #[serde(default)]
    domain: String,
    /// `postgres`, `mysql` or `none` (SQLite).
    #[serde(default = "default_database")]
    database: String,
    #[serde(default = "default_true")]
    redis: bool,
    /// Runs `queue:work` as a service.
    #[serde(default = "default_true")]
    worker: bool,
}

impl Default for Server {
    fn default() -> Self {
        Self { domain: String::new(), database: default_database(), redis: true, worker: true }
    }
}

fn default_database() -> String {
    "postgres".into()
}

fn default_port() -> u16 {
    22
}

fn default_keep() -> usize {
    5
}

fn default_true() -> bool {
    true
}

const SHIPPED: &[&str] = &["views", "public", "lang", "config"];

fn load(root: &Path) -> Result<Config, String> {
    let text = std::fs::read_to_string(root.join("deploy.toml"))
        .map_err(|_| "No deploy.toml here. Run `rustvel deploy:setup` to make one.".to_string())?;
    let config: Config = toml::from_str(&text).map_err(|e| format!("deploy.toml: {e}"))?;
    // It goes into shell commands on the server, some run as root and not all quoted: only plain characters.
    let plain = config.path.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c));
    if config.path.trim_end_matches('/').is_empty() || !plain {
        return Err("deploy.toml: `path` must be a plain folder path (letters, digits, `/`, `.`, `_` and `-`).".into());
    }
    Ok(config)
}

fn binary_name(root: &Path, config: &Config) -> String {
    config.binary.clone().unwrap_or_else(|| crate_name(root))
}

fn crate_name(root: &Path) -> String {
    std::fs::read_to_string(root.join("Cargo.toml"))
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("name = ").map(|n| n.trim_matches('"').to_string())))
        .unwrap_or_else(|| "app".into())
}

struct Runner {
    dry_run: bool,
}

impl Runner {
    fn run(&self, what: &str, command: &mut Command) -> Result<(), String> {
        println!("  {what}");
        if self.dry_run {
            println!("    $ {command:?}");
            return Ok(());
        }
        let status = command.status().map_err(|e| format!("couldn't run {:?}: {e}", command.get_program()))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("{what} failed ({status})"))
        }
    }

    fn remote(&self, config: &Config, what: &str, script: &str) -> Result<(), String> {
        self.run(
            what,
            Command::new("ssh")
                .args(["-p", &config.port.to_string(), "-o", "BatchMode=yes"])
                .arg(format!("{}@{}", config.user, config.host))
                .arg(format!("set -e; {script}")),
        )
    }
}

fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

pub(crate) fn deploy(root: &Path, args: &[String]) -> Result<(), String> {
    let config = load(root)?;
    let runner = Runner { dry_run: flag(args, "--dry-run") };
    let binary = binary_name(root, &config);
    let base = config.path.trim_end_matches('/');
    let release = release_name();
    let dir = format!("{base}/releases/{release}");

    if !flag(args, "--no-build") {
        if config.assets && root.join("package.json").exists() {
            let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
            runner
                .run("Building assets (npm run build)", Command::new(npm).args(["run", "build"]).current_dir(root))?;
        }
        let mut cargo = Command::new("cargo");
        cargo.args(["build", "--release"]).current_dir(root);
        if let Some(target) = &config.target {
            cargo.args(["--target", target]);
        }
        runner.run("Building the app (cargo build --release)", &mut cargo)?;
    }
    let built: PathBuf = match &config.target {
        Some(target) => root.join("target").join(target).join("release").join(&binary),
        None => root.join("target/release").join(&binary),
    };
    if !runner.dry_run && !built.exists() {
        return Err(format!("{} wasn't built.", built.display()));
    }

    runner.remote(
        &config,
        "Making the release folder",
        &format!("mkdir -p '{dir}' '{base}/shared/storage' && touch '{base}/shared/.env'"),
    )?;

    let destination = format!("{}@{}:{dir}/", config.user, config.host);
    let mut rsync = Command::new("rsync");
    rsync.args(["-az", "--delete", "-e", &format!("ssh -p {} -o BatchMode=yes", config.port)]).current_dir(root);
    // Relative to the app folder (rsync runs there): an absolute `C:\\...` path would read as a remote host `C:`.
    rsync.arg(built.strip_prefix(root).unwrap_or(&built));
    for item in SHIPPED {
        if root.join(item).exists() {
            rsync.arg(item);
        }
    }
    rsync.arg(&destination);
    // A release that never went live mustn't stay behind: rollback would switch to it, and it counts toward `keep`.
    let discard = |err: String| {
        let _ = runner.remote(&config, "Removing the unfinished release", &format!("rm -rf '{dir}'"));
        err
    };
    runner.run("Uploading", &mut rsync).map_err(discard)?;

    let mut script = format!(
        "cd '{dir}' && ln -sfn '{base}/shared/.env' .env && rm -rf storage && ln -sfn '{base}/shared/storage' storage"
    );
    if config.migrate {
        script.push_str(&format!(" && RUSTVEL_BASE='{dir}' ./{binary} migrate"));
    }
    if config.doctor {
        // After migrating, so pending migrations don't count; a problem (debug on, no key, a database it can't
        // reach) stops here, before the release goes live, and the unfinished release is removed.
        // Apps on a Rustvel without `doctor` skip it rather than fail.
        script.push_str(&format!(
            " && if ./{binary} help 2>&1 | grep -q '^  doctor '; then RUSTVEL_BASE='{dir}' ./{binary} doctor; fi"
        ));
    }
    runner.remote(&config, "Linking shared files, migrating and checking", &script).map_err(discard)?;
    runner.remote(
        &config,
        "Going live",
        &format!("ln -sfn '{dir}' '{base}/current.tmp' && mv -Tf '{base}/current.tmp' '{base}/current'"),
    )?;
    if let Some(restart) = &config.restart {
        runner.remote(&config, "Restarting", restart)?;
    }
    runner.remote(
        &config,
        &format!("Keeping the last {} releases", config.keep),
        &format!("cd '{base}/releases' && ls -1 | sort -r | tail -n +{} | xargs -r rm -rf", config.keep.max(1) + 1),
    )?;
    println!("\n  Deployed {release} to {}.", config.host);
    Ok(())
}

/// Switches `current` back to the release before it.
pub(crate) fn rollback(root: &Path, args: &[String]) -> Result<(), String> {
    let config = load(root)?;
    let runner = Runner { dry_run: flag(args, "--dry-run") };
    let base = config.path.trim_end_matches('/');
    runner.remote(
        &config,
        "Switching to the previous release",
        &format!(
            "cd '{base}' && live=$(basename \"$(readlink current)\") && \
             previous=$(ls -1 releases | sort -r | grep -A1 -x \"$live\" | sed -n 2p) && \
             test -n \"$previous\" && ln -sfn \"{base}/releases/$previous\" current.tmp && mv -Tf current.tmp current && \
             rm -rf \"releases/$live\" && echo \"  Now on $previous\""
        ),
    )?;
    if let Some(restart) = &config.restart {
        runner.remote(&config, "Restarting", restart)?;
    }
    Ok(())
}

/// Writes `deploy.toml` and, in `deploy/`, a systemd service and a Caddy site for the server.
pub(crate) fn setup(root: &Path) -> Result<(), String> {
    let name = crate_name(root);
    let files = [
        (
            "deploy.toml",
            format!(
                "# `rustvel deploy` reads this. Any Linux server you can SSH into works.\nhost = \"203.0.113.10\"\nuser = \"deploy\"\npath = \"/home/deploy/{name}\"\nrestart = \"sudo systemctl restart {name} && sudo systemctl restart {name}-worker\"   # drop the worker if [server] worker = false\n# port = 22\n# keep = 5\n# target = \"x86_64-unknown-linux-gnu\"   # when building on another OS\n\n# What `rustvel server:provision` sets up on a fresh Ubuntu or Debian server.\n[server]\ndomain = \"\"                # example.com, for HTTPS\ndatabase = \"postgres\"        # postgres, mysql or none (SQLite)\nredis = true\nworker = true\n"
            ),
        ),
        (
            "deploy/app.service",
            format!(
                "# Copy to /etc/systemd/system/{name}.service, then: sudo systemctl enable --now {name}\n[Unit]\nDescription={name}\nAfter=network.target\n\n[Service]\nUser=deploy\nWorkingDirectory=/home/deploy/{name}/current\nEnvironment=RUSTVEL_BASE=/home/deploy/{name}/current\nExecStart=/home/deploy/{name}/current/{name} serve\nRestart=always\n\n[Install]\nWantedBy=multi-user.target\n"
            ),
        ),
        (
            "deploy/worker.service",
            format!(
                "# The queue worker. Copy to /etc/systemd/system/{name}-worker.service\n[Unit]\nDescription={name} queue worker\nAfter=network.target\n\n[Service]\nUser=deploy\nWorkingDirectory=/home/deploy/{name}/current\nEnvironment=RUSTVEL_BASE=/home/deploy/{name}/current\nExecStart=/home/deploy/{name}/current/{name} queue:work\nRestart=always\n\n[Install]\nWantedBy=multi-user.target\n"
            ),
        ),
        (
            "deploy/Caddyfile",
            "# HTTPS in front of the app. Replace the domain; the app listens on app.port (8000).\nexample.com {\n    reverse_proxy 127.0.0.1:8000\n}\n".to_string(),
        ),
    ];
    for (path, body) in files {
        let full = root.join(path);
        if full.exists() {
            println!("  Kept {path} (already there)");
            continue;
        }
        crate::write(&full, &body)?;
        println!("  Created {path}");
    }
    println!(
        "\n  Edit deploy.toml, put the app's .env in <path>/shared/.env on the server, then run `rustvel deploy`."
    );
    Ok(())
}

fn unit(name: &str, user: &str, path: &str, command: &str, what: &str) -> String {
    format!(
        "[Unit]\nDescription={name} {what}\nAfter=network.target\n\n[Service]\nUser={user}\nWorkingDirectory={path}/current\n\
         Environment=RUSTVEL_BASE={path}/current\nExecStart={path}/current/{name} {command}\nRestart=always\nRestartSec=2\n\n\
         [Install]\nWantedBy=multi-user.target\n"
    )
}

/// The script `server:provision` runs as root on a fresh Ubuntu or Debian server.
pub(crate) fn provision_script(config: &Config, name: &str, app_key: &str, db_password: &str) -> String {
    let user = &config.user;
    let path = config.path.trim_end_matches('/');
    let s = &config.server;
    let mut packages = vec!["curl", "ca-certificates", "gnupg", "ufw", "fail2ban", "unattended-upgrades", "rsync"];
    match s.database.as_str() {
        "postgres" => packages.push("postgresql"),
        "mysql" => packages.push("mariadb-server"),
        _ => {}
    }
    if s.redis {
        packages.push("redis-server");
    }
    let database = match s.database.as_str() {
        "postgres" => format!(
            "if ! sudo -u postgres psql -tAc \"SELECT 1 FROM pg_roles WHERE rolname='{name}'\" | grep -q 1; then\n  \
             sudo -u postgres psql -c \"CREATE USER {name} WITH PASSWORD '{db_password}'\"\n  \
             sudo -u postgres createdb -O {name} {name}\n  \
             echo 'DATABASE_URL=postgres://{name}:{db_password}@127.0.0.1:5432/{name}' >> {path}/shared/.env\nfi\n"
        ),
        "mysql" => format!(
            "if ! mysql -e \"SELECT 1 FROM mysql.user WHERE user='{name}'\" | grep -q 1; then\n  \
             mysql -e \"CREATE DATABASE IF NOT EXISTS {name}; CREATE USER '{name}'@'localhost' IDENTIFIED BY '{db_password}'; \
             GRANT ALL ON {name}.* TO '{name}'@'localhost';\"\n  \
             echo 'DATABASE_URL=mysql://{name}:{db_password}@127.0.0.1:3306/{name}' >> {path}/shared/.env\nfi\n"
        ),
        _ => format!(
            "grep -q '^DATABASE_URL=' {path}/shared/.env || echo 'DATABASE_URL=sqlite://{path}/shared/storage/database.sqlite?mode=rwc' >> {path}/shared/.env\n"
        ),
    };
    let site = if s.domain.is_empty() { ":80".to_string() } else { s.domain.clone() };
    let worker = if s.worker {
        format!(
            "cat > /etc/systemd/system/{name}-worker.service <<'UNIT'\n{}UNIT\nsystemctl enable {name}-worker\n",
            unit(name, user, path, "queue:work", "queue worker")
        )
    } else {
        String::new()
    };
    let restarts = if s.worker {
        format!("/usr/bin/systemctl restart {name}, /usr/bin/systemctl restart {name}-worker")
    } else {
        format!("/usr/bin/systemctl restart {name}")
    };
    format!(
        r#"#!/usr/bin/env bash
# Sets up a fresh Ubuntu or Debian server for {name}. Safe to run again.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive

echo "==> Packages"
apt-get update -q
apt-get install -y -q {packages}
if ! command -v caddy >/dev/null; then
  curl -1sLf 'https://dl.cloudsmith.io/public/caddy/stable/gpg.key' | gpg --dearmor --yes -o /usr/share/keyrings/caddy-stable-archive-keyring.gpg
  curl -1sLf 'https://dl.cloudsmith.io/public/caddy/stable/debian.deb.txt' > /etc/apt/sources.list.d/caddy-stable.list
  apt-get update -q && apt-get install -y -q caddy
fi

echo "==> The {user} user"
id -u {user} >/dev/null 2>&1 || useradd --create-home --shell /bin/bash {user}
mkdir -p /home/{user}/.ssh
if [ -f /root/.ssh/authorized_keys ] && [ ! -f /home/{user}/.ssh/authorized_keys ]; then
  cp /root/.ssh/authorized_keys /home/{user}/.ssh/authorized_keys
fi
chown -R {user}:{user} /home/{user}/.ssh && chmod 700 /home/{user}/.ssh
echo "{user} ALL=(root) NOPASSWD: {restarts}" > /etc/sudoers.d/{name}
chmod 440 /etc/sudoers.d/{name}

echo "==> Folders and .env"
mkdir -p {path}/releases {path}/shared/storage/app/public {path}/shared/storage/logs {path}/shared/storage/framework
if [ ! -f {path}/shared/.env ]; then
  cat > {path}/shared/.env <<'ENV'
APP_ENV=production
APP_DEBUG=false
APP_KEY={app_key}
APP_HOST=127.0.0.1
APP_PORT=8000
{redis_env}ENV
fi

echo "==> Database"
{database}chown -R {user}:{user} {path}
chmod 600 {path}/shared/.env

echo "==> Services"
cat > /etc/systemd/system/{name}.service <<'UNIT'
{app_unit}UNIT
{worker}systemctl daemon-reload
systemctl enable {name}

echo "==> Caddy"
cat > /etc/caddy/Caddyfile <<'CADDY'
{site} {{
    encode gzip
    reverse_proxy 127.0.0.1:8000
}}
CADDY
systemctl reload caddy || systemctl restart caddy

echo "==> Firewall"
ufw allow OpenSSH
ufw allow 80/tcp
ufw allow 443/tcp
ufw --force enable

echo "==> Done. Now run: rustvel deploy"
"#,
        packages = packages.join(" "),
        redis_env = if s.redis {
            "REDIS_URL=redis://127.0.0.1:6379
"
        } else {
            ""
        },
        app_unit = unit(name, user, path, "serve", "web server"),
    )
}

/// `rustvel server:provision`: installs what the app needs on a fresh server, over SSH as root.
pub(crate) fn provision(root: &Path, args: &[String]) -> Result<(), String> {
    let config = load(root)?;
    let name = binary_name(root, &config);
    let plain = |t: &str| !t.is_empty() && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !plain(&name)
        || !plain(&config.user)
        || !matches!(config.server.database.as_str(), "postgres" | "mysql" | "none")
    {
        return Err("deploy.toml: the app name and user may only use letters, digits, - and _; database is postgres, mysql or none.".into());
    }
    if config.server.domain.contains(|c: char| c.is_whitespace() || "{}'\"$`;".contains(c)) {
        return Err("deploy.toml: `server.domain` must be a plain domain name.".into());
    }
    let script = provision_script(&config, &name, &rustvel_crypto::generate_key(), &rustvel_crypto::random_string(32));
    if flag(args, "--dry-run") {
        println!("{script}");
        return Ok(());
    }
    println!("  Setting up {} as root (this takes a few minutes)...", config.host);
    let mut child = Command::new("ssh")
        .args(["-p", &config.port.to_string(), "-o", "BatchMode=yes"])
        .arg(format!("root@{}", config.host))
        .arg("bash -s")
        .stdin(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("couldn't run ssh: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        stdin.write_all(script.as_bytes()).map_err(|e| e.to_string())?;
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("provisioning failed ({status})"));
    }
    println!("\n  {} is ready. Run `rustvel deploy`.", config.host);
    Ok(())
}

fn release_name() -> String {
    let now = rustvel_core::time::DateTime::now().to_string();
    now.chars().filter(char::is_ascii_digit).collect()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    #[cfg(unix)]
    fn provision_script_is_valid_bash() {
        for (database, domain, redis) in
            [("postgres", "shop.example.com", true), ("mysql", "", false), ("none", "", true)]
        {
            let config: Config = toml::from_str(&format!(
                "host = \"203.0.113.10\"\nuser = \"deploy\"\npath = \"/home/deploy/shop\"\n[server]\ndatabase = \"{database}\"\ndomain = \"{domain}\"\nredis = {redis}\n"
            ))
            .unwrap();
            let script = provision_script(&config, "shop", "base64:key", "pw");
            let file = std::env::temp_dir().join(format!("rustvel-provision-{database}.sh"));
            std::fs::write(&file, &script).unwrap();
            let check = std::process::Command::new("bash").arg("-n").arg(&file).output().unwrap();
            assert!(check.status.success(), "{}", String::from_utf8_lossy(&check.stderr));
            assert!(script.contains("ExecStart=/home/deploy/shop/current/shop serve"));
            assert_eq!(script.contains("redis-server"), redis);
            assert!(script.contains(if domain.is_empty() { ":80 {" } else { "shop.example.com {" }));
            let _ = std::fs::remove_file(file);
        }
    }

    /// Deploys to a folder on this machine through stand-in `ssh` and `rsync` commands.
    #[test]
    #[cfg(unix)]
    fn deploys_and_rolls_back() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = std::env::temp_dir().join(format!("rustvel-deploy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let (app, server, bin) = (tmp.join("app"), tmp.join("server"), tmp.join("bin"));
        for dir in [app.join("views"), app.join("target/release"), server.clone(), bin.clone()] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(app.join("views/home.html"), "hi").unwrap();
        let fake_app = app.join("target/release/shop");
        std::fs::write(
            app.join("deploy.toml"),
            format!("host = \"example.test\"\nuser = \"deploy\"\npath = \"{}\"\nbinary = \"shop\"\nkeep = 2\nrestart = \"echo restarted >> {}/ran.log\"\n", server.display(), server.display()),
        )
        .unwrap();
        let script = |path: &Path, body: &str| {
            std::fs::write(path, body).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        script(&fake_app, "#!/bin/sh\necho \"$1\" >> \"$RUSTVEL_BASE/../../ran.log\"\n");
        // ssh: run the last argument here. rsync: copy, dropping "user@host:".
        script(&bin.join("ssh"), "#!/bin/sh\nfor last; do :; done\nsh -c \"$last\"\n");
        script(&bin.join("rsync"), "#!/bin/sh\nfor last; do :; done\ndest=${last#*:}\nshift 4\nwhile [ $# -gt 1 ]; do cp -r \"$1\" \"$dest\"; shift; done\n");
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default());
        std::env::set_var("PATH", path);

        let args = vec!["--no-build".to_string()];
        deploy(&app, &args).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        deploy(&app, &args).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        deploy(&app, &args).unwrap();

        let releases: Vec<_> = std::fs::read_dir(server.join("releases")).unwrap().collect();
        assert_eq!(releases.len(), 2, "only `keep` releases stay");
        let live = std::fs::canonicalize(server.join("current")).unwrap();
        assert!(live.join("views/home.html").exists() && live.join("shop").exists());
        assert!(std::fs::symlink_metadata(live.join(".env")).unwrap().file_type().is_symlink());
        let log = std::fs::read_to_string(server.join("ran.log")).unwrap();
        assert_eq!(log.matches("migrate").count(), 3);
        assert_eq!(log.matches("restarted").count(), 3);

        rollback(&app, &[]).unwrap();
        let now = std::fs::canonicalize(server.join("current")).unwrap();
        assert_ne!(now, live, "back on the release before");
        assert_eq!(std::fs::read_dir(server.join("releases")).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(tmp);
    }
}
