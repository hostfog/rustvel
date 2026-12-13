//! The commands every app has: `cargo run -- <command>`.

use std::{fs, io};

use rustvel_routing::RouteInfo;

use crate::App;

const BUILT_IN: &[(&str, &str)] = &[
    ("serve", "Start the web server [--port N]"),
    ("route:list", "Show every route"),
    ("key:generate", "Set a new APP_KEY in .env"),
    ("about", "Show the app's settings"),
    ("doctor", "Check the settings before going live; fails on problems [--env production]"),
    ("env", "Show the current environment"),
    ("config:show", "Show the config, or one section or key [app | app.name]"),
    ("cache:clear", "Empty the cache"),
    ("migrate", "Run the migrations not run yet [--seed]"),
    ("migrate:rollback", "Undo the last batch of migrations [--step N]"),
    ("migrate:reset", "Undo every migration"),
    ("migrate:fresh", "Drop every table, then migrate [--seed]"),
    ("migrate:status", "Show which migrations have run"),
    ("db:seed", "Fill the database with the app's seeder"),
    ("db:wipe", "Drop every table"),
    ("queue:work", "Run queued jobs [--queue default] [--once] [--sleep 3]"),
    ("queue:failed", "List failed jobs"),
    ("queue:retry", "Put failed jobs back on the queue [id|all]"),
    ("queue:flush", "Delete every failed job"),
    ("queue:clear", "Delete the jobs waiting on a queue [--queue default]"),
    ("queue:size", "Show how many jobs wait on a queue [--queue default]"),
    ("queue:batches", "List job batches and their progress"),
    ("search:import", "Send searchable models to the search engine [table]"),
    ("oauth:client", "Make an OAuth client: <name> <redirect url> [--public]"),
    ("oauth:purge", "Delete revoked and expired OAuth tokens and codes"),
    ("schedule:run", "Run the scheduled tasks that are due (call every minute)"),
    ("schedule:work", "Run the scheduler in the foreground, every minute"),
    ("schedule:list", "Show the scheduled tasks"),
    ("down", "Put the app in maintenance mode [--secret word]"),
    ("up", "Bring the app out of maintenance mode"),
];

pub(crate) async fn run(app: App, args: Vec<String>) -> io::Result<()> {
    let name = args.first().cloned().unwrap_or_else(|| "serve".into());
    let rest = args.iter().skip(1).cloned().collect::<Vec<_>>();

    match name.as_str() {
        "serve" => match flag(&rest, "--port") {
            Some(port) => {
                let host: String = rustvel_core::config::get_or("app.host", "127.0.0.1".to_string());
                app.serve_on(&format!("{host}:{port}")).await
            }
            None => app.serve().await,
        },
        "route:list" => {
            print_routes(&app.route_list());
            Ok(())
        }
        "key:generate" => key_generate(rest.iter().any(|a| a == "--show")),
        "about" => {
            about();
            Ok(())
        }
        "doctor" => doctor(&app, flag(&rest, "--env")).await,
        "migrate" | "migrate:rollback" | "migrate:reset" | "migrate:fresh" | "migrate:status" | "db:seed"
        | "db:wipe" => database(&app, &name, &rest).await.map_err(|e| io::Error::other(e.to_string())),
        "env" => {
            println!(
                "  The app is in the [{}] environment.",
                rustvel_core::config::get_or("app.env", "local".to_string())
            );
            Ok(())
        }
        "config:show" => config_show(rest.first().map(String::as_str)),
        "oauth:client" => {
            app.run_boot();
            let (Some(name), Some(redirect)) = (rest.first(), rest.get(1)) else {
                return Err(io::Error::other("Usage: oauth:client <name> <redirect url> [--public]"));
            };
            let public = rest.iter().any(|a| a == "--public");
            let (id, secret) = crate::oauth::create_client(name, redirect, !public, None)
                .await
                .map_err(|e| io::Error::other(e.to_string()))?;
            println!("  Client ID:     {id}");
            match secret {
                Some(secret) => println!(
                    "  Client secret: {secret}\n  Keep the secret safe: it isn't stored and can't be shown again."
                ),
                None => println!("  A public client: it signs in with PKCE and has no secret."),
            }
            Ok(())
        }
        "oauth:purge" => {
            app.run_boot();
            let now = rustvel_core::time::now();
            let mut gone = 0;
            for name in ["oauth_auth_codes", "oauth_refresh_tokens", "oauth_access_tokens"] {
                let mut query = rustvel_db::table(name)
                    .where_group(|q| q.where_("revoked", true).or_where_op("expires_at", "<", now.clone()));
                if name == "oauth_access_tokens" {
                    // An expired access token is still needed while its refresh token can be used to renew it.
                    query = query.where_not_exists(
                        rustvel_db::table("oauth_refresh_tokens")
                            .where_column("oauth_refresh_tokens.access_token_id", "=", "oauth_access_tokens.id")
                            .where_("oauth_refresh_tokens.revoked", false)
                            .where_op("oauth_refresh_tokens.expires_at", ">=", now.clone()),
                    );
                }
                gone += query.delete().await.map_err(|e| io::Error::other(e.to_string()))?;
            }
            println!("  {gone} old token(s) and code(s) deleted.");
            Ok(())
        }
        "search:import" => {
            app.run_boot();
            let done = rustvel_search::import_registered(rest.first().map(String::as_str))
                .await
                .map_err(|e| io::Error::other(e.to_string()))?;
            if done.is_empty() {
                println!("  Nothing registered: call search::register::<Model>() at boot.");
            }
            for (table, rows) in done {
                println!("  {table}: {rows} imported");
            }
            Ok(())
        }
        "cache:clear" => {
            app.run_boot();
            rustvel_cache::flush().await;
            println!("  Cache cleared.");
            Ok(())
        }
        "queue:work" | "queue:failed" | "queue:retry" | "queue:flush" | "queue:clear" | "queue:size"
        | "queue:batches" => {
            app.run_boot();
            queue(&name, &rest).await.map_err(|e| io::Error::other(e.to_string()))
        }
        "schedule:run" => {
            app.run_boot();
            schedule_run(&app, &rustvel_core::time::DateTime::now()).await;
            Ok(())
        }
        "schedule:work" => {
            app.run_boot();
            println!("  Running the scheduler each minute. Ctrl+C stops it.");
            loop {
                let wait = 60 - rustvel_core::time::unix() % 60;
                tokio::select! {
                    _ = tokio::time::sleep(std::time::Duration::from_secs(wait as u64)) => {}
                    () = rustvel_core::shutdown_signal() => return Ok(()),
                }
                schedule_run(&app, &rustvel_core::time::DateTime::now()).await;
            }
        }
        "schedule:list" => {
            app.run_boot();
            for task in rustvel_schedule::all() {
                println!("  {:16} {}", task.cron.source, task.name);
            }
            Ok(())
        }
        "down" => {
            crate::support::down(flag(&rest, "--secret"))?;
            println!("  The app is in maintenance mode.");
            Ok(())
        }
        "up" => {
            crate::support::up()?;
            println!("  The app is live.");
            Ok(())
        }
        "list" | "help" | "--help" | "-h" => {
            help(&app);
            Ok(())
        }
        _ => {
            app.run_boot();
            let Some(command) = app.commands.iter().find(|c| c.name == name) else {
                eprintln!("Unknown command `{name}`.\n");
                help(&app);
                std::process::exit(2);
            };
            (command.run)(rest).await
        }
    }
}

pub(crate) fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let at = args.iter().position(|a| a == name)?;
    args.get(at + 1).map(String::as_str)
}

async fn database(app: &App, name: &str, args: &[String]) -> rustvel_db::Result<()> {
    use rustvel_db::migrate;

    app.run_boot();
    let all = app.all_migrations();
    let seed = args.iter().any(|a| a == "--seed");
    let list = |done: Vec<String>, verb: &str| {
        if done.is_empty() {
            println!("  Nothing to {verb}.");
        }
        for n in done {
            println!("  {n}");
        }
    };
    match name {
        "migrate" => list(migrate::run(&all).await?, "migrate"),
        "migrate:rollback" => {
            let steps = flag(args, "--step").and_then(|s| s.parse().ok()).unwrap_or(1);
            list(migrate::rollback(&all, steps).await?, "roll back");
        }
        "migrate:reset" => list(migrate::reset(&all).await?, "roll back"),
        "migrate:fresh" => {
            println!("  Dropped all tables.");
            list(migrate::fresh(&all).await?, "migrate");
        }
        "migrate:status" => {
            for (n, batch) in migrate::status(&all).await? {
                match batch {
                    Some(b) => println!("  Ran      [{b}] {n}"),
                    None => println!("  Pending      {n}"),
                }
            }
        }
        "db:wipe" => {
            migrate::drop_all_tables().await?;
            println!("  Dropped all tables.");
        }
        _ => {}
    }
    if name == "db:seed" || (seed && matches!(name, "migrate" | "migrate:fresh")) {
        match &app.seeder {
            Some(seeder) => {
                seeder().await?;
                println!("  Database seeded.");
            }
            None => println!("  No seeder: add one with App::seeder."),
        }
    }
    Ok(())
}

async fn queue(name: &str, args: &[String]) -> rustvel_db::Result<()> {
    use rustvel_db::table;

    match name {
        "queue:work" => {
            let queue = flag(args, "--queue").unwrap_or("default");
            if args.iter().any(|a| a == "--once") {
                println!("  {:?}", rustvel_queue::work_once(queue).await?);
            } else {
                let sleep = flag(args, "--sleep").and_then(|s| s.parse().ok()).unwrap_or(3);
                rustvel_queue::work(queue, sleep).await?;
            }
        }
        "queue:failed" => {
            for row in table("failed_jobs").order_by("id", "asc").get().await? {
                let payload: serde_json::Value =
                    serde_json::from_str(row["payload"].as_str().unwrap_or("{}")).unwrap_or_default();
                println!(
                    "  #{}  {}  {}  {}",
                    row["id"],
                    row["failed_at"].as_str().unwrap_or(""),
                    payload["job"].as_str().unwrap_or("?"),
                    row["exception"].as_str().unwrap_or("")
                );
            }
        }
        "queue:retry" => {
            let id = args.first().filter(|a| *a != "all").and_then(|a| a.parse().ok());
            println!("  {} job(s) back on the queue.", rustvel_queue::retry(id).await?);
        }
        "queue:clear" => {
            let queue = flag(args, "--queue").unwrap_or("default");
            println!("  {} job(s) deleted from `{queue}`.", rustvel_queue::clear(queue).await?);
        }
        "queue:size" => {
            let queue = flag(args, "--queue").unwrap_or("default");
            println!("  {} job(s) waiting on `{queue}`.", rustvel_queue::size(queue).await?);
        }
        "queue:batches" => {
            let rows = table("job_batches").order_by("id", "desc").limit(50).get().await?;
            if rows.is_empty() {
                println!("  No batches.");
            }
            for row in rows {
                let id = row["id"].as_i64().unwrap_or(0);
                if let Some(b) = rustvel_queue::batch(id).await? {
                    let state = if b.finished { "finished" } else { "running" };
                    println!(
                        "  #{id}  {:24} {:>3}%  {} of {} left, {} failed  {state}",
                        b.name,
                        b.progress(),
                        b.pending,
                        b.total,
                        b.failed
                    );
                }
            }
        }
        _ => {
            println!("  {} failed job(s) deleted.", table("failed_jobs").delete().await?);
        }
    }
    Ok(())
}

/// Runs what's due: commands as their own process, functions here.
async fn schedule_run(app: &App, now: &rustvel_core::time::DateTime) {
    let due = rustvel_schedule::due(now);
    if due.is_empty() {
        println!("  No scheduled tasks are due.");
    }
    let locks = rustvel_core::base_path().join("storage/framework/schedule");
    for task in due {
        let lock = locks
            .join(format!("{:x}", task.name.bytes().fold(0u64, |h, b| h.wrapping_mul(31).wrapping_add(u64::from(b)))));
        if task.without_overlapping {
            let _ = fs::create_dir_all(&locks);
            if fs::OpenOptions::new().write(true).create_new(true).open(&lock).is_err() {
                println!("  Skipping {} (still running)", task.name);
                continue;
            }
        }
        println!("  Running {}", task.name);
        let result = match &task.action {
            rustvel_schedule::Action::Call(run) => run().await,
            rustvel_schedule::Action::Command(name, args) => run_process(app, name, args).await,
        };
        if let Err(err) = result {
            tracing::error!("scheduled task {} failed: {err}", task.name);
        }
        if task.without_overlapping {
            let _ = fs::remove_file(&lock);
        }
    }
}

async fn run_process(_app: &App, name: &str, args: &[String]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let status = tokio::process::Command::new(exe).arg(name).args(args).status().await.map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("exited with {status}"))
    }
}

fn help(app: &App) {
    println!("Rustvel {}\n\nUsage: cargo run -- <command> [options]\n\nCommands:", crate::VERSION);
    let rows: Vec<(&str, &str)> =
        BUILT_IN.iter().copied().chain(app.commands.iter().map(|c| (c.name.as_str(), c.about.as_str()))).collect();
    let width = rows.iter().map(|(n, _)| n.len()).max().unwrap_or(0);
    for (name, about) in rows {
        println!("  {name:width$}  {about}");
    }
}

fn key_generate(show_only: bool) -> io::Result<()> {
    let key = rustvel_crypto::generate_key();
    if show_only {
        println!("{key}");
        return Ok(());
    }
    let path = rustvel_core::base_path().join(".env");
    let current = fs::read_to_string(&path).unwrap_or_default();
    let mut found = false;
    let mut lines: Vec<String> = current
        .lines()
        .map(|line| {
            if line.starts_with("APP_KEY=") {
                found = true;
                format!("APP_KEY={key}")
            } else {
                line.to_string()
            }
        })
        .collect();
    if !found {
        lines.push(format!("APP_KEY={key}"));
    }
    fs::write(&path, lines.join("\n") + "\n")?;
    println!("Application key set in {}.", path.display());
    Ok(())
}

/// `doctor`: what would go wrong in production, before it does. Problems make it exit with an error, so a deploy
/// script can stop on them; warnings are worth a look but can be right for your setup.
async fn doctor(app: &App, env: Option<&str>) -> io::Result<()> {
    let get = |key: &str, default: &str| rustvel_core::config::get_or(key, default.to_string());
    let env = env.map(str::to_string).unwrap_or_else(|| get("app.env", "production"));
    let live = env == "production";
    let (mut problems, mut warnings) = (Vec::<String>::new(), Vec::<String>::new());

    if let Err(err) = rustvel_crypto::load_key() {
        problems.push(format!("{err}"));
    }
    if live && rustvel_core::debug() {
        problems
            .push("APP_DEBUG is on: error pages would show code and settings to anyone. Set APP_DEBUG=false.".into());
    }
    let url = get("app.url", "");
    if live && !url.starts_with("https://") {
        warnings.push(format!("APP_URL is `{url}`: links in emails and redirects won't use HTTPS."));
    }
    if live && !rustvel_core::config::get_or("session.secure", true) {
        problems.push("session.secure is false: the sign-in cookie would also travel over plain HTTP.".into());
    }
    let origins: Vec<String> = rustvel_core::config::get("cors.allowed_origins").unwrap_or_default();
    if origins.iter().any(|o| o == "*") && rustvel_core::config::get_or("cors.supports_credentials", false) {
        problems.push("CORS allows every origin with credentials; list the sites in cors.allowed_origins.".into());
    }
    if live {
        let session = get("session.driver", "file");
        if session == "memory" {
            problems.push("SESSION_DRIVER=memory: everyone is signed out on each restart or deploy.".into());
        }
        if get("queue.driver", "sync") == "sync" {
            warnings.push(
                "QUEUE_DRIVER=sync: queued jobs run during the request. Use database or redis, and run queue:work."
                    .into(),
            );
        }
        if matches!(get("mail.mailer", "log").as_str(), "log" | "array") {
            warnings.push("MAIL_MAILER sends nothing: password resets and verification emails won't arrive.".into());
        }
        if get("cache.store", "memory") == "memory" {
            warnings.push("CACHE_STORE=memory: rate limits and locks aren't shared between processes.".into());
        }
    }
    for dir in ["storage/logs", "storage/framework", "storage/app"] {
        let path = rustvel_core::base_path().join(dir);
        let probe = path.join(".doctor");
        let writable = std::fs::create_dir_all(&path).and_then(|()| std::fs::write(&probe, b"")).is_ok();
        let _ = std::fs::remove_file(&probe);
        if !writable {
            problems.push(format!("{} can't be written to: give the app's user write access.", path.display()));
        }
    }
    if rustvel_core::config::get::<String>("database.url").is_some_and(|u| !u.is_empty()) {
        app.run_boot();
        match rustvel_db::migrate::status(&app.all_migrations()).await {
            Ok(rows) => {
                let pending = rows.iter().filter(|(_, batch)| batch.is_none()).count();
                if pending > 0 {
                    warnings.push(format!("{pending} migration(s) haven't run: `migrate` before serving."));
                }
            }
            Err(err) => problems.push(format!("The database can't be reached: {err}")),
        }
    }

    println!("  Checking for the [{env}] environment\n");
    for p in &problems {
        println!("  \x1b[31m✗\x1b[0m {p}");
    }
    for w in &warnings {
        println!("  \x1b[33m!\x1b[0m {w}");
    }
    if problems.is_empty() && warnings.is_empty() {
        println!("  \x1b[32m✓\x1b[0m Ready to go live.");
    }
    if !problems.is_empty() {
        // A plain message and a failing exit code, so `rustvel doctor && rustvel deploy` stops here.
        println!("\n  {} problem(s) to fix before going live.", problems.len());
        std::process::exit(1);
    }
    Ok(())
}

fn about() {
    let get = |key: &str, default: &str| rustvel_core::config::get_or(key, default.to_string());
    let rows = [
        ("Rustvel", crate::VERSION.to_string()),
        ("Name", get("app.name", "Rustvel")),
        ("Environment", get("app.env", "local")),
        ("Debug", rustvel_core::debug().to_string()),
        ("URL", get("app.url", "http://127.0.0.1:8000")),
        ("Key", if rustvel_crypto::load_key().is_ok() { "set".into() } else { "MISSING".into() }),
        ("Session driver", get("session.driver", "file")),
        ("Base path", rustvel_core::base_path().display().to_string()),
    ];
    for (k, v) in rows {
        println!("  {k:16}{v}");
    }
}

/// Prints config as TOML. Values whose key looks secret are masked.
fn config_show(key: Option<&str>) -> io::Result<()> {
    let config = rustvel_core::config::current();
    let value = match key {
        Some(key) => config.value(key).cloned().ok_or_else(|| io::Error::other(format!("no config at `{key}`")))?,
        None => toml::Value::Table(config.sections().clone()),
    };
    let value = mask(value);
    match value {
        toml::Value::Table(table) => print!("{}", toml::to_string_pretty(&table).map_err(io::Error::other)?),
        other => println!("{other}"),
    }
    Ok(())
}

fn mask(value: toml::Value) -> toml::Value {
    match value {
        toml::Value::Table(table) => toml::Value::Table(
            table
                .into_iter()
                .map(|(k, v)| {
                    let secret = ["password", "secret", "key", "token"].iter().any(|s| k.to_lowercase().contains(s));
                    let shown = match &v {
                        toml::Value::String(s) if secret && !s.is_empty() => toml::Value::String("********".into()),
                        _ => mask(v),
                    };
                    (k, shown)
                })
                .collect(),
        ),
        other => other,
    }
}

fn print_routes(routes: &[RouteInfo]) {
    let width = |f: fn(&RouteInfo) -> usize| routes.iter().map(f).max().unwrap_or(0);
    let (mw, pw, nw) =
        (width(|r| r.methods.len()), width(|r| r.path.len()), width(|r| r.name.as_deref().unwrap_or("").len()));
    for r in routes {
        let middleware =
            if r.middleware.is_empty() { String::new() } else { format!("  [{}]", r.middleware.join(", ")) };
        println!(
            "  {:mw$}  {:pw$}  {:nw$}  {}{middleware}",
            r.methods,
            r.path,
            r.name.as_deref().unwrap_or(""),
            r.action
        );
    }
    println!("\n  Showing {} routes", routes.len());
}
