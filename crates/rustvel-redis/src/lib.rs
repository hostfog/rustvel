//! One Redis connection for the app, shared by the cache, sessions and queues that use Redis.
//!
//! `config/redis.toml`: `url = "${REDIS_URL:redis://127.0.0.1:6379}"`.
//!
//! ```ignore
//! let mut redis = rustvel::redis::connection().await?;
//! let _: () = redis.set("greeting", "hello").await?;
//! ```

use redis::aio::ConnectionManager;
use tokio::sync::OnceCell;

pub use redis::{cmd, AsyncCommands, RedisError, Script};

static CONNECTION: OnceCell<ConnectionManager> = OnceCell::const_new();

/// The shared connection (cheap to clone; it reconnects by itself).
pub async fn connection() -> Result<ConnectionManager, RedisError> {
    CONNECTION
        .get_or_try_init(|| async {
            let url: String = rustvel_core::config::get_or("redis.url", "redis://127.0.0.1:6379".to_string());
            ConnectionManager::new(redis::Client::open(url)?).await
        })
        .await
        .cloned()
}

/// Every key the framework writes starts with this (`redis.prefix`, empty by default), so apps can share a server.
pub fn key(name: &str) -> String {
    let prefix: String = rustvel_core::config::get_or("redis.prefix", String::new());
    format!("{prefix}{name}")
}
