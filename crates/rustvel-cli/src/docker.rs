//! `rustvel docker`: the app and its services (database, Redis, mail catcher, search) in Docker.
//!
//! ```sh
//! rustvel docker:install --with postgres,redis,mailpit
//! rustvel docker up -d             # docker compose up -d
//! rustvel docker cargo test        # runs in the app container
//! rustvel docker down
//! ```

use std::path::Path;
use std::process::Command;

const SERVICES: &[&str] = &["postgres", "mysql", "redis", "mailpit", "meilisearch", "minio"];

fn service(name: &str) -> &'static str {
    match name {
        "postgres" => {
            r#"  postgres:
    image: postgres:17
    environment:
      POSTGRES_DB: app
      POSTGRES_USER: app
      POSTGRES_PASSWORD: secret
    ports: ["${FORWARD_DB_PORT:-5432}:5432"]
    volumes: [postgres:/var/lib/postgresql/data]
    healthcheck:
      test: ["CMD", "pg_isready", "-U", "app"]
      interval: 5s
"#
        }
        "mysql" => {
            r#"  mysql:
    image: mysql:8.4
    environment:
      MYSQL_DATABASE: app
      MYSQL_USER: app
      MYSQL_PASSWORD: secret
      MYSQL_ROOT_PASSWORD: secret
    ports: ["${FORWARD_DB_PORT:-3306}:3306"]
    volumes: [mysql:/var/lib/mysql]
    healthcheck:
      test: ["CMD", "mysqladmin", "ping", "-psecret"]
      interval: 5s
"#
        }
        "redis" => {
            r#"  redis:
    image: redis:7-alpine
    ports: ["${FORWARD_REDIS_PORT:-6379}:6379"]
    volumes: [redis:/data]
"#
        }
        "mailpit" => {
            r#"  mailpit:
    image: axllent/mailpit:latest
    ports: ["${FORWARD_MAILPIT_PORT:-1025}:1025", "${FORWARD_MAILPIT_DASHBOARD_PORT:-8025}:8025"]
"#
        }
        "meilisearch" => {
            r#"  meilisearch:
    image: getmeili/meilisearch:v1.11
    environment:
      MEILI_NO_ANALYTICS: "true"
    ports: ["${FORWARD_MEILISEARCH_PORT:-7700}:7700"]
    volumes: [meilisearch:/meili_data]
"#
        }
        _ => {
            r#"  minio:
    image: minio/minio:latest
    command: server /data --console-address ":8900"
    environment:
      MINIO_ROOT_USER: docker
      MINIO_ROOT_PASSWORD: password
    ports: ["${FORWARD_MINIO_PORT:-9000}:9000", "${FORWARD_MINIO_CONSOLE_PORT:-8900}:8900"]
    volumes: [minio:/data]
"#
        }
    }
}

/// The `.env` lines that point the app at the containers.
fn env_lines(chosen: &[&str]) -> Vec<String> {
    let mut lines = vec!["APP_HOST=0.0.0.0".to_string()];
    if chosen.contains(&"postgres") {
        lines.push("DATABASE_URL=postgres://app:secret@postgres:5432/app".into());
    } else if chosen.contains(&"mysql") {
        lines.push("DATABASE_URL=mysql://app:secret@mysql:3306/app".into());
    }
    if chosen.contains(&"redis") {
        lines.push("REDIS_URL=redis://redis:6379".into());
    }
    if chosen.contains(&"mailpit") {
        lines.extend(["MAIL_MAILER=smtp", "MAIL_HOST=mailpit", "MAIL_PORT=1025"].map(String::from));
    }
    if chosen.contains(&"meilisearch") {
        lines.extend(["SEARCH_DRIVER=meilisearch", "MEILISEARCH_HOST=http://meilisearch:7700"].map(String::from));
    }
    if chosen.contains(&"minio") {
        lines.extend(
            [
                "AWS_ACCESS_KEY_ID=docker",
                "AWS_SECRET_ACCESS_KEY=password",
                "AWS_BUCKET=local",
                "AWS_ENDPOINT=http://minio:9000",
            ]
            .map(String::from),
        );
    }
    lines
}

pub(crate) fn install(root: &Path, args: &[String]) -> Result<(), String> {
    let with = args
        .iter()
        .position(|a| a == "--with")
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
        .unwrap_or("postgres,redis,mailpit");
    let chosen: Vec<&str> = with.split(',').map(str::trim).filter(|s| !s.is_empty()).collect();
    if let Some(bad) = chosen.iter().find(|s| !SERVICES.contains(s)) {
        return Err(format!("`{bad}` isn't a service Docker knows. Pick from: {}", SERVICES.join(", ")));
    }

    let depends: String = chosen.iter().map(|s| format!("      - {s}\n")).collect();
    let volumes: String = chosen.iter().filter(|s| **s != "mailpit").map(|s| format!("  {s}:\n")).collect();
    let services: String = chosen.iter().map(|s| service(s)).collect();
    let compose = format!(
        r#"# `rustvel docker up` starts these; `rustvel docker down` stops them.
services:
  app:
    image: rust:1-bookworm
    working_dir: /app
    command: cargo run -- serve
    env_file: .env
    environment:
      APP_HOST: 0.0.0.0
      CARGO_TARGET_DIR: /target
    ports: ["${{APP_PORT:-8000}}:8000"]
    volumes:
      - .:/app
      - cargo:/usr/local/cargo/registry
      - target:/target
{depends_on}
{services}
volumes:
  cargo:
  target:
{volumes}"#,
        depends_on = if depends.is_empty() { String::new() } else { format!("    depends_on:\n{depends}") },
    );
    crate::write(&root.join("docker-compose.yml"), &compose)?;

    let binary = std::fs::read_to_string(root.join("Cargo.toml"))
        .ok()
        .and_then(|t| t.lines().find_map(|l| l.strip_prefix("name = ").map(|n| n.trim_matches('"').to_string())))
        .unwrap_or_else(|| "app".into());
    // Only the folders the app has: an API app has no `views`, and COPY of a missing folder stops the build.
    let copies: String = ["views", "public", "lang", "config"]
        .iter()
        .filter(|dir| root.join(dir).exists())
        .map(|dir| format!("COPY {dir} {dir}\n"))
        .collect();
    let dockerfile = format!(
        r#"# A production image: `docker build -t {binary} .`, then `docker run -p 8000:8000 --env-file .env {binary}`.
FROM rust:1-bookworm AS build
WORKDIR /app
COPY . .
RUN cargo build --release

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=build /app/target/release/{binary} /app/{binary}
{copies}RUN mkdir -p storage/app/public storage/logs storage/framework && useradd --system app && chown -R app storage
USER app
ENV APP_HOST=0.0.0.0 APP_ENV=production
EXPOSE 8000
CMD ["/app/{binary}", "serve"]
"#
    );
    crate::write(&root.join("Dockerfile"), &dockerfile)?;
    crate::write(
        &root.join(".dockerignore"),
        "target\nnode_modules\n.env\nstorage/logs\nstorage/framework\n*.sqlite\n",
    )?;

    println!("  Created docker-compose.yml, Dockerfile and .dockerignore ({}).", chosen.join(", "));
    println!("\n  Point the app at the containers in .env:\n");
    for line in env_lines(&chosen) {
        println!("    {line}");
    }
    println!("\n  Then: rustvel docker up -d");
    Ok(())
}

/// `docker up/down/ps/logs/build/pull/restart/stop` go to `docker compose`; anything else runs in the app container.
pub(crate) fn run(root: &Path, args: &[String]) -> Result<(), String> {
    if !root.join("docker-compose.yml").exists() {
        return Err("No docker-compose.yml here. Run `rustvel docker:install` first.".into());
    }
    let compose_commands = ["up", "down", "ps", "logs", "build", "pull", "restart", "stop", "start", "config"];
    let mut command = Command::new("docker");
    command.arg("compose").current_dir(root);
    match args.first().map(String::as_str) {
        None => {
            command.arg("ps");
        }
        Some(first) if compose_commands.contains(&first) => {
            command.args(args);
        }
        Some("shell") => {
            command.args(["exec", "app", "bash"]);
        }
        Some(_) => {
            command.args(["exec", "app"]).args(args);
        }
    }
    let status = command.status().map_err(|e| format!("couldn't run docker: {e}. Is Docker installed?"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("docker compose {} failed", args.join(" ")))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn writes_compose_files() {
        let root = std::env::temp_dir().join(format!("rustvel-docker-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"shop\"\n").unwrap();
        super::install(&root, &["--with".into(), "mysql,redis,meilisearch".into()]).unwrap();
        let compose = std::fs::read_to_string(root.join("docker-compose.yml")).unwrap();
        for part in ["  app:", "  mysql:", "  redis:", "  meilisearch:", "      - mysql\n", "  target:\n"] {
            assert!(compose.contains(part), "{part} in {compose}");
        }
        assert!(!compose.contains("postgres"));
        assert!(std::fs::read_to_string(root.join("Dockerfile"))
            .unwrap()
            .contains("COPY --from=build /app/target/release/shop /app/shop"));
        assert!(super::install(&root, &["--with".into(), "oracle".into()]).is_err());
        let _ = std::fs::remove_dir_all(root);
    }
}
