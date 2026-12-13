//! `rustvel`: makes new apps, writes boilerplate, and runs the app's own commands.
//!
//! ```text
//! rustvel new blog
//! rustvel make:model Post --migration
//! rustvel migrate          # same as: cargo run -- migrate
//! ```

mod deploy;
mod docker;
mod make;
mod types;
mod watch;
mod wizard;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs};

mod templates {
    include!(concat!(env!("OUT_DIR"), "/starter.rs"));
}

const HELP: &str = "Rustvel 1.0

Usage:
  rustvel new [name]                  Make a new app, asking what you'd like (type, database, Docker, git)
  rustvel new <name> --yes            Make one with the recommended defaults, no questions
      --react [--ssr] | --spa | --vue | --live | --plain | --api      the type of app (React is the default)
      --db sqlite|postgres|mysql   --docker   --no-install   --no-git   --reset-preferences
  rustvel link [path]                 Point this app at a Rustvel checkout (until it is on crates.io)
  rustvel make:<thing> <Name> [options]            Write boilerplate (run inside an app)
  rustvel <command> [args]                         Run one of the app's commands (cargo run -- ...)

Generators:
  make:controller Name [--resource]   src/controllers/name_controller.rs
  make:model Name [--migration]       src/models/name.rs (and a migration)
  make:migration create_posts_table   database/migrations/create_posts_table.rs
  make:request StorePost              a validated form in src/requests/
  make:middleware EnsureAdmin         src/middleware/ensure_admin.rs
  make:job ProcessPodcast             src/jobs/process_podcast.rs
  make:mail OrderShipped              src/mail/order_shipped.rs
  make:seeder UserSeeder              database/seeders/user_seeder.rs
  make:test PostTest                  tests/post_test.rs
  make:resource PostResource          src/resources/post_resource.rs (JSON for APIs)
  make:event OrderShipped             src/events/order_shipped.rs
  make:listener SendShipmentNotice [--event OrderShipped]
  make:policy PostPolicy              src/policies/post_policy.rs
  make:notification InvoicePaid       src/notifications/invoice_paid.rs
  make:command SendReport             src/commands/send_report.rs
  make:factory PostFactory            database/factories/post_factory.rs
  make:component Alert                views/components/alert.html
  make:rule Uppercase                 src/rules/uppercase.rs (a validation rule)
  make:observer PostObserver          src/observers/post_observer.rs (model events)
  make:channel Orders                 src/channels/orders.rs (who may listen)
  make:enum Status                    src/enums/status.rs
  make:exception PaymentFailed        src/exceptions/payment_failed.rs
  make:view posts.show                views/posts/show.html
  make:config billing                 config/billing.toml
  make:cast Lowercase                 src/casts/lowercase.rs
  make:scope Active                   src/scopes/active.rs
  make:trait Publishable              src/traits/publishable.rs
  make:class PriceCalculator          src/support/price_calculator.rs
  make:feature NewCheckout            src/features/new_checkout.rs (a feature flag)
  make:live Counter                   src/live/counter.rs + views/live/counter.html
  make:page Posts/Index               resources/js/Pages/Posts/Index.jsx (or .vue)

Development:
  rustvel serve --watch               rebuild and restart when a .rs or .toml file changes
  rustvel dev                         the same, plus Vite with hot reloading (npm run dev)

Deploying (any Linux server over SSH):
  rustvel types [--check]             TypeScript types and Zod schemas from your models and requests
  rustvel deploy:setup                write deploy.toml and systemd/Caddy files to fill in
  rustvel deploy [--dry-run]          build, upload, migrate, switch to the new release, restart
  rustvel deploy:rollback             back to the release before
  rustvel server:provision [--dry-run] set up a fresh Ubuntu/Debian server for the app (as root over SSH)

Docker:
  rustvel docker:install [--with postgres,redis,mailpit,mysql,meilisearch,minio]
  rustvel docker up -d | down | ps | logs   docker compose, for the app and its services
  rustvel docker cargo test              anything else runs in the app container

App commands (from the app itself):
  serve, route:list, migrate, migrate:fresh, db:seed, queue:work, schedule:run, key:generate, down, up, ...
  Run `rustvel help` inside an app for the full list.";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("-V" | "--version") => {
            println!("rustvel {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        None | Some("-h" | "--help") => {
            println!("{HELP}");
            Ok(())
        }
        Some("new") => new_app(&args[1..]),
        Some(cmd) if cmd.starts_with("make:") => app_root().and_then(|root| make::run(&root, cmd, &args[1..])),
        Some("serve") if args.iter().any(|a| a == "--watch") => app_root().and_then(|root| watch::run(&root, &args)),
        Some("dev") => app_root().and_then(|root| watch::dev(&root)),
        Some("deploy") => app_root().and_then(|root| deploy::deploy(&root, &args[1..])),
        Some("deploy:rollback") => app_root().and_then(|root| deploy::rollback(&root, &args[1..])),
        Some("deploy:setup") => app_root().and_then(|root| deploy::setup(&root)),
        Some("server:provision") => app_root().and_then(|root| deploy::provision(&root, &args[1..])),
        Some("link") => app_root().and_then(|root| link(&root, &args[1..])),
        Some("docker:install") => app_root().and_then(|root| docker::install(&root, &args[1..])),
        Some("docker") => app_root().and_then(|root| docker::run(&root, &args[1..])),
        Some("types") => app_root().and_then(|root| types::run(&root, &args[1..])),
        Some(_) => pass_through(&args),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("  {err}");
            ExitCode::FAILURE
        }
    }
}

/// The app this command runs in: the nearest folder up with a `routes/` folder and a `Cargo.toml`.
fn app_root() -> Result<PathBuf, String> {
    let mut dir = env::current_dir().map_err(|e| e.to_string())?;
    loop {
        if dir.join("Cargo.toml").exists() && dir.join("routes").is_dir() {
            return Ok(dir);
        }
        if !dir.pop() {
            return Err("Not inside a Rustvel app (no Cargo.toml with a routes/ folder above here).".into());
        }
    }
}

/// Anything else is the app's own command: `rustvel migrate` runs `cargo run --quiet -- migrate`.
fn pass_through(args: &[String]) -> Result<(), String> {
    let root = app_root()?;
    let status = Command::new("cargo")
        .args(["run", "--quiet", "--"])
        .args(args)
        .current_dir(root)
        .status()
        .map_err(|e| format!("couldn't run cargo: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("the command exited with {status}"))
    }
}

/// `my-blog` → `my_blog`; a crate name must start with a letter.
fn crate_name(name: &str) -> Result<String, String> {
    let crate_name: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' }).collect();
    if !crate_name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return Err(format!("`{name}` must start with a letter"));
    }
    Ok(crate_name)
}

/// `my-blog` → `My Blog`.
fn title(name: &str) -> String {
    name.split(['-', '_', ' '])
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut chars = w.chars();
            chars.next().map(|c| c.to_uppercase().chain(chars).collect::<String>()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn new_app(args: &[String]) -> Result<(), String> {
    create(&wizard::resolve(args)?)
}

/// Where Rustvel's source is, if known: the `--path` given, `RUSTVEL_PATH`, or the checkout this command was built from.
fn checkout(path: Option<&str>) -> Result<Option<PathBuf>, String> {
    let root = match path {
        Some(path) => Some(fs::canonicalize(path).map_err(|e| format!("{path}: {e}"))?),
        None => env::var_os("RUSTVEL_PATH")
            .map(PathBuf::from)
            .into_iter()
            .chain([Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")])
            .find(|dir| dir.join("crates/rustvel/Cargo.toml").exists())
            .and_then(|dir| fs::canonicalize(dir).ok()),
    };
    Ok(root)
}

/// A path as Cargo.toml wants it: forward slashes, and without the `\\?\` prefix Windows adds when resolving.
fn toml_path(path: &Path) -> String {
    let text = path.display().to_string().replace('\\', "/");
    // A network share comes back as `\\?\UNC\server\share\...`, which is `//server/share/...`.
    match text.strip_prefix("//?/UNC/") {
        Some(share) => format!("//{share}"),
        None => text.strip_prefix("//?/").unwrap_or(&text).to_string(),
    }
}

/// The dependency line for the app: a checkout when given (or when this command was built from one), else the
/// published version.
fn rustvel_dependency(path: Option<&str>) -> Result<String, String> {
    Ok(match checkout(path)? {
        Some(root) => format!("{{ path = {:?} }}", toml_path(&root.join("crates/rustvel"))),
        None => format!("\"{}\"", env!("CARGO_PKG_VERSION")),
    })
}

/// `rustvel link [path]`: points this app at a Rustvel checkout, for when the crate isn't on crates.io yet.
fn link(root: &Path, args: &[String]) -> Result<(), String> {
    let source = checkout(args.first().map(String::as_str))?
        .ok_or("Couldn't find Rustvel's source. Give its folder: rustvel link C:\\path\\to\\rustvel")?;
    let manifest = root.join("Cargo.toml");
    let text = fs::read_to_string(&manifest).map_err(|e| e.to_string())?;
    let line = format!("rustvel = {{ path = {:?} }}", toml_path(&source.join("crates/rustvel")));
    let mut found = false;
    let linked: Vec<String> = text
        .lines()
        .map(|l| {
            if l.trim_start().starts_with("rustvel =") {
                found = true;
                line.clone()
            } else {
                l.to_string()
            }
        })
        .collect();
    if !found {
        return Err("No `rustvel = ...` line in Cargo.toml.".into());
    }
    write(&manifest, &(linked.join("\n") + "\n"))?;
    println!("  Linked this app to {}", toml_path(&source));
    Ok(())
}

/// The `DATABASE_URL` for a new app's `.env`.
fn database_url(database: wizard::Database, crate_name: &str) -> String {
    match database {
        wizard::Database::Sqlite => "sqlite://database/database.sqlite".into(),
        wizard::Database::Postgres => format!("postgres://app:secret@127.0.0.1:5432/{crate_name}"),
        wizard::Database::Mysql => format!("mysql://app:secret@127.0.0.1:3306/{crate_name}"),
    }
}

fn run_quietly(dir: &Path, program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .current_dir(dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn create(choices: &wizard::Choices) -> Result<(), String> {
    use wizard::Frontend;

    let dir = PathBuf::from(&choices.name);
    if dir.exists() {
        return Err(format!("{} already exists.", dir.display()));
    }
    let crate_name = crate_name(dir.file_name().and_then(|n| n.to_str()).unwrap_or(&choices.name))?;
    let dependency = rustvel_dependency(choices.path.as_deref())?;
    let absolute = env::current_dir().map(|d| d.join(&dir)).unwrap_or_else(|_| dir.clone());
    println!("\n  Creating a new Rustvel app in {}.\n  Using: {}\n", absolute.display(), choices.summary());

    let key = rustvel_crypto::generate_key();
    let fill = |body: &str| {
        body.replace("__CRATE__", &crate_name)
            .replace("__NAME__", &title(&crate_name))
            .replace("__RUSTVEL_DEP__", &dependency)
    };
    for (path, body) in templates::STARTER {
        let target = match *path {
            "Cargo.toml.tpl" => "Cargo.toml".to_string(),
            "gitignore" => ".gitignore".to_string(),
            other => other.to_string(),
        };
        write(&dir.join(target), &fill(body))?;
    }
    match choices.frontend {
        Frontend::React => {
            inertia_kit(&dir, templates::REACT, &fill)?;
            if choices.ssr {
                enable_ssr(&dir)?;
            }
        }
        Frontend::Spa => spa_kit(&dir, &fill)?,
        Frontend::Vue => inertia_kit(&dir, templates::VUE, &fill)?,
        Frontend::Live => live_kit(&dir, &fill)?,
        Frontend::Plain => {}
        Frontend::Api => api_kit(&dir, &fill)?,
    }

    let env_example = dir.join(".env.example");
    let text = fs::read_to_string(&env_example).unwrap_or_default();
    let text = text.replace(
        "DATABASE_URL=sqlite://database/database.sqlite",
        &format!("DATABASE_URL={}", database_url(choices.database, &crate_name)),
    );
    write(&env_example, &text)?;
    write(&dir.join(".env"), &text.replace("APP_KEY=", &format!("APP_KEY={key}")))?;

    if choices.docker {
        let services = format!(
            "{}redis,mailpit",
            if choices.database == wizard::Database::Sqlite {
                String::new()
            } else {
                format!("{},", choices.database.key())
            }
        );
        docker::install(&dir, &["--with".to_string(), services])?;
    }

    let mut installed = false;
    if choices.install && dir.join("package.json").exists() {
        println!("  Installing JavaScript dependencies with npm...\n");
        let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
        installed = Command::new(npm)
            .args(["install", "--no-audit", "--no-fund"])
            .current_dir(&dir)
            .status()
            .is_ok_and(|s| s.success());
        if !installed {
            println!("\n  npm install didn't finish. Run it yourself in {}.", dir.display());
        }
    }
    if choices.git && run_quietly(&dir, "git", &["init", "-q"]) {
        run_quietly(&dir, "git", &["add", "-A"]);
        run_quietly(&dir, "git", &["commit", "-q", "-m", "Initial commit from rustvel new"]);
        println!("  Initialized a git repository.");
    }

    println!("\n  Success! Created {} at {}\n", title(&crate_name), absolute.display());
    println!("  Inside that directory, you can run several commands:\n");
    if choices.frontend.uses_node() {
        println!("    rustvel dev         Starts the server and Vite together, with hot reloading");
    } else {
        println!("    rustvel serve --watch   Starts the server, restarting when your code changes");
    }
    println!("    rustvel migrate     Creates the database tables");
    println!("    rustvel make:model  Writes a model (and its migration with -m)");
    println!("    cargo test          Runs the tests");
    println!("    rustvel deploy      Builds and ships the app to a server\n");
    println!("  We suggest that you begin by typing:\n");
    println!("    cd {}", choices.name);
    if choices.frontend.uses_node() && !installed {
        println!("    npm install");
    }
    if choices.docker {
        println!("    rustvel docker up -d");
    } else if choices.database != wizard::Database::Sqlite {
        println!("    # start {} and check DATABASE_URL in .env", choices.database.key());
    }
    println!("    cargo run -- migrate");
    println!("    {}\n", if choices.frontend.uses_node() { "rustvel dev" } else { "rustvel serve --watch" });
    Ok(())
}

/// The API kit: the starter without its pages, and with token routes in their place.
fn api_kit(dir: &Path, fill: &dyn Fn(&str) -> String) -> Result<(), String> {
    for old in [
        "views",
        "resources",
        "public/css",
        "public/js",
        "vite.config.js",
        "package.json",
        "src/controllers/auth_controller.rs",
        "src/controllers/home_controller.rs",
    ] {
        let path = dir.join(old);
        if path.is_dir() {
            fs::remove_dir_all(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        } else {
            let _ = fs::remove_file(path);
        }
    }
    for (path, body) in templates::API {
        if *path == "README.api.md" {
            let readme = fs::read_to_string(dir.join("README.md")).unwrap_or_default();
            write(&dir.join("README.md"), &format!("{}\n\n{body}", readme.trim_end()))?;
            continue;
        }
        write(&dir.join(path), &fill(body))?;
    }
    Ok(())
}

/// What the SPA kit shares with the React kit: the styles, the components and the build setup.
const SPA_SHARED: &[&str] = &[
    "resources/css/",
    "resources/js/components/",
    "resources/js/lib/utils.ts",
    "resources/js/__tests__/setup.ts",
    "resources/js/__tests__/components.test.tsx",
    "tsconfig.json",
    "vite.config.ts",
];

/// The React single-page kit: React Router in the browser, JSON from Rust.
fn spa_kit(dir: &Path, fill: &dyn Fn(&str) -> String) -> Result<(), String> {
    for old in [
        "views/welcome.html",
        "views/dashboard.html",
        "views/auth/login.html",
        "views/auth/register.html",
        "views/auth/forgot-password.html",
        "views/auth/reset-password.html",
        "views/auth/verify-email.html",
        "resources/js/app.js",
        "resources/css/app.css",
        "vite.config.js",
        "src/controllers/auth_controller.rs",
        "src/controllers/home_controller.rs",
    ] {
        let _ = fs::remove_file(dir.join(old));
    }
    let shared = templates::REACT.iter().filter(|(path, _)| SPA_SHARED.iter().any(|prefix| path.starts_with(prefix)));
    for (path, body) in shared.chain(templates::SPA.iter()) {
        if path.starts_with("README.") {
            let readme = fs::read_to_string(dir.join("README.md")).unwrap_or_default();
            write(&dir.join("README.md"), &format!("{}\n\n{body}", readme.trim_end()))?;
            continue;
        }
        write(&dir.join(path), &fill(body))?;
    }
    // The types file comes from this app's own models and requests.
    types::run(dir, &[])
}

/// `--ssr`: builds the server bundle with the assets, and turns server-side rendering on in `.env`.
fn enable_ssr(dir: &Path) -> Result<(), String> {
    let package = dir.join("package.json");
    let json = fs::read_to_string(&package).map_err(|e| e.to_string())?;
    write(
        &package,
        &json.replace(
            "\"build\": \"tsc --noEmit && vite build\"",
            "\"build\": \"tsc --noEmit && vite build && vite build --ssr resources/js/ssr.tsx --outDir bootstrap/ssr\"",
        ),
    )?;
    let env = dir.join(".env.example");
    let text = fs::read_to_string(&env).unwrap_or_default();
    write(&env, &text.replace("INERTIA_SSR=false", "INERTIA_SSR=true"))?;
    Ok(())
}

/// The live starter kit: the Jinja app plus a live component on the dashboard.
fn live_kit(dir: &Path, fill: &dyn Fn(&str) -> String) -> Result<(), String> {
    for (path, body) in templates::LIVE {
        if *path == "README.live.md" {
            let readme = fs::read_to_string(dir.join("README.md")).unwrap_or_default();
            write(&dir.join("README.md"), &format!("{}\n\n{body}", readme.trim_end()))?;
            continue;
        }
        write(&dir.join(path), &fill(body))?;
    }
    let lib = dir.join("src/lib.rs");
    let code = fs::read_to_string(&lib).map_err(|e| e.to_string())?;
    write(&lib, &code.replacen("pub mod jobs;", "pub mod jobs;\npub mod live;", 1))?;
    let console = dir.join("routes/console.rs");
    let code = fs::read_to_string(&console).map_err(|e| e.to_string())?;
    write(&console, &code.replacen("{", "{\n    live::register::<crate::live::TodoList>();", 1))?;
    Ok(())
}

/// The React or Vue starter kit: the same app, with its pages in JavaScript through Inertia.
fn inertia_kit(dir: &Path, overlay: &[(&str, &str)], fill: &dyn Fn(&str) -> String) -> Result<(), String> {
    // The Jinja pages and plain assets give way to the kit's own.
    for old in [
        "views/welcome.html",
        "views/dashboard.html",
        "views/auth/login.html",
        "views/auth/register.html",
        "views/auth/forgot-password.html",
        "views/auth/reset-password.html",
        "views/auth/verify-email.html",
        "resources/js/app.js",
        "resources/css/app.css",
    ] {
        let _ = fs::remove_file(dir.join(old));
    }
    let _ = fs::remove_dir(dir.join("resources/css"));
    if overlay.iter().any(|(p, _)| *p == "vite.config.ts") {
        let _ = fs::remove_file(dir.join("vite.config.js"));
    }

    for (path, body) in overlay {
        if *path == "env.append" {
            let env = dir.join(".env.example");
            let text = fs::read_to_string(&env).unwrap_or_default();
            write(&env, &format!("{}\n{}", text.trim_end(), body))?;
            continue;
        }
        if path.starts_with("README.") {
            let readme = fs::read_to_string(dir.join("README.md")).unwrap_or_default();
            write(&dir.join("README.md"), &format!("{}\n\n{body}", readme.trim_end()))?;
            continue;
        }
        write(&dir.join(path), &fill(body))?;
    }

    let ignore = dir.join(".gitignore");
    let ignored = fs::read_to_string(&ignore).unwrap_or_default();
    write(&ignore, &format!("{}/bootstrap/ssr\n", ignored))?;

    let controller = dir.join("src/controllers/auth_controller.rs");
    let mut code = fs::read_to_string(&controller).map_err(|e| e.to_string())?;
    for (view, page) in [
        ("auth.login", "Auth/Login"),
        ("auth.register", "Auth/Register"),
        ("auth.verify-email", "Auth/VerifyEmail"),
        ("auth.forgot-password", "Auth/ForgotPassword"),
        ("auth.reset-password", "Auth/ResetPassword"),
    ] {
        code = code.replace(&format!("view(\"{view}\""), &format!("inertia::render(\"{page}\""));
    }
    write(&controller, &code)?;

    let lib = dir.join("src/lib.rs");
    let code = fs::read_to_string(&lib).map_err(|e| e.to_string())?;
    let code = code.replace("        .broadcasting()", "        .broadcasting()\n        .inertia()");
    write(&lib, &code)?;

    let routes = dir.join("routes/console.rs");
    let code = fs::read_to_string(&routes).map_err(|e| e.to_string())?;
    if !code.contains("inertia::share") {
        let code = code.replacen(
            "{",
            "{\n    inertia::share(\"appName\", || json_value!(config::<String>(\"app.name\")));",
            1,
        );
        write(&routes, &code)?;
    }
    Ok(())
}

pub(crate) fn write(path: &Path, body: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::write(path, body).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_paths_become_toml_paths() {
        assert_eq!(
            toml_path(Path::new(r"\\?\C:\Users\me\rustvel\crates\rustvel")),
            "C:/Users/me/rustvel/crates/rustvel"
        );
        assert_eq!(toml_path(Path::new("/src/rustvel")), "/src/rustvel");
    }

    #[test]
    fn names() {
        assert_eq!(crate_name("my-blog").unwrap(), "my_blog");
        assert!(crate_name("1st").is_err());
        assert_eq!(title("my_blog"), "My Blog");
    }

    #[test]
    fn starter_is_embedded() {
        let paths: Vec<&str> = templates::STARTER.iter().map(|(p, _)| *p).collect();
        for needed in ["Cargo.toml.tpl", "src/lib.rs", "routes/web.rs", "views/layouts/app.html", "tests/app.rs"] {
            assert!(paths.contains(&needed), "{needed} missing");
        }
    }
}
