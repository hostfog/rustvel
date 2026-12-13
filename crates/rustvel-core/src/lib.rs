//! The parts every Rustvel app starts with: `.env`, config and logging.

pub mod config;
pub mod fake;
pub mod time;

pub use config::Config;

use std::path::PathBuf;

/// The app's root folder: `RUSTVEL_BASE` when set, otherwise the current folder.
pub fn base_path() -> PathBuf {
    std::env::var_os("RUSTVEL_BASE").map(PathBuf::from).or_else(|| std::env::current_dir().ok()).unwrap_or_default()
}

/// Reads `.env` (when there is one), then `config/*.toml`. A config set earlier (by a test) is kept.
pub fn boot() -> std::io::Result<()> {
    let base = base_path();
    let _ = dotenvy::from_path(base.join(".env"));
    config::set_if_unset(Config::load(base.join("config"))?);
    Ok(())
}

/// Starts logging. `log.channel` is `stderr` (the default) or `file` (`storage/logs/rustvel.log`); `RUST_LOG` wins
/// over `app.log` for the level, which is `info` by default.
pub fn init_logging() {
    use tracing_subscriber::EnvFilter;

    let level: String = config::get_or("app.log", "info".to_string());
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(level));
    let builder = tracing_subscriber::fmt().with_env_filter(filter).with_target(false);
    if config::get_or("log.channel", "stderr".to_string()) == "file" {
        let dir = base_path().join("storage/logs");
        let file = std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::OpenOptions::new().create(true).append(true).open(dir.join("rustvel.log")));
        if let Ok(file) = file {
            let _ = builder.with_ansi(false).with_writer(std::sync::Mutex::new(file)).try_init();
            return;
        }
    }
    let _ = builder.try_init();
}

/// Whether the app runs in debug mode (`app.debug`), which shows error details in responses.
pub fn debug() -> bool {
    config::get_or("app.debug", false)
}

/// A record that wasn't found. Any error whose source chain holds this becomes a 404 response.
#[derive(Debug, Clone)]
pub struct NotFound(pub String);

impl std::fmt::Display for NotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} not found", self.0)
    }
}

impl std::error::Error for NotFound {}

/// Resolves on Ctrl+C or SIGTERM: what systemd, Docker and `rustvel deploy` send to stop the app. The server, the
/// queue worker and the scheduler wait for it so they can stop between pieces of work, not halfway through one.
pub async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
}
