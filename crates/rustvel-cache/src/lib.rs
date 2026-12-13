//! The cache.
//!
//! `config/cache.toml`: `store = "memory"` (the default; per process), `store = "file"` (kept in
//! `storage/framework/cache`, shared by every process on the server) or `store = "redis"` (shared by every server).
//!
//! ```ignore
//! cache::put("greeting", "hello", 60).await;
//! let stats: Stats = cache::remember("stats", 300, || async { compute_stats().await }).await;
//! let hits = cache::increment("hits", 1).await;
//! ```

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

/// How long to keep a value, in seconds. `0` keeps it until it's removed.
pub type Seconds = u64;

trait Store: Send + Sync {
    fn get(&self, key: &str) -> Option<Value>;
    fn put(&self, key: &str, value: Value, ttl: Seconds);
    fn forget(&self, key: &str) -> bool;
    fn flush(&self);
    /// Adds `by` and returns the new number; the expiry, if any, stays as it was.
    fn increment(&self, key: &str, by: i64, ttl: Seconds) -> i64;
    /// Stores only if the key is missing; returns whether it stored.
    fn add(&self, key: &str, value: Value, ttl: Seconds) -> bool;
}

fn expires(ttl: Seconds) -> i64 {
    if ttl == 0 {
        0
    } else {
        rustvel_core::time::unix() + ttl as i64
    }
}

/// Times are whole seconds, so the second it expires in still counts: a TTL of N lasts at least N seconds, never
/// a few milliseconds because it was set just before a second ticked over.
fn live(expires_at: i64) -> bool {
    expires_at == 0 || expires_at >= rustvel_core::time::unix()
}

#[derive(Default)]
struct MemoryStore(Mutex<HashMap<String, (Value, i64)>>);

impl MemoryStore {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, (Value, i64)>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Store for MemoryStore {
    fn get(&self, key: &str) -> Option<Value> {
        let mut map = self.map();
        match map.get(key) {
            Some((v, exp)) if live(*exp) => Some(v.clone()),
            Some(_) => {
                map.remove(key);
                None
            }
            None => None,
        }
    }

    fn put(&self, key: &str, value: Value, ttl: Seconds) {
        let mut map = self.map();
        if map.len() > 100_000 {
            map.retain(|_, (_, exp)| live(*exp));
        }
        map.insert(key.to_string(), (value, expires(ttl)));
    }

    fn forget(&self, key: &str) -> bool {
        self.map().remove(key).is_some()
    }

    fn flush(&self) {
        self.map().clear();
    }

    fn increment(&self, key: &str, by: i64, ttl: Seconds) -> i64 {
        let mut map = self.map();
        let entry = map.entry(key.to_string()).or_insert((Value::from(0), expires(ttl)));
        if !live(entry.1) {
            *entry = (Value::from(0), expires(ttl));
        }
        let n = entry.0.as_i64().unwrap_or(0) + by;
        entry.0 = Value::from(n);
        n
    }

    fn add(&self, key: &str, value: Value, ttl: Seconds) -> bool {
        let mut map = self.map();
        if map.get(key).is_some_and(|(_, exp)| live(*exp)) {
            return false;
        }
        map.insert(key.to_string(), (value, expires(ttl)));
        true
    }
}

/// One JSON file per key, named by a hash of the key. A process-wide lock keeps read-modify-write steps whole.
struct FileStore {
    dir: PathBuf,
    lock: Mutex<()>,
}

impl FileStore {
    fn path(&self, key: &str) -> PathBuf {
        // FNV-1a: stable across runs and builds, unlike the std hasher.
        let hash = key.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3));
        self.dir.join(format!("{hash:016x}"))
    }

    fn read(&self, key: &str) -> Option<(Value, i64)> {
        let text = std::fs::read_to_string(self.path(key)).ok()?;
        let stored: (String, Value, i64) = serde_json::from_str(&text).ok()?;
        (stored.0 == key && live(stored.2)).then_some((stored.1, stored.2))
    }

    fn write(&self, key: &str, value: &Value, expires_at: i64) {
        static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let _ = std::fs::create_dir_all(&self.dir);
        let path = self.path(key);
        // A name of its own, so two processes writing the same key don't share (and clobber) one temp file.
        let n = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = path.with_extension(format!("{}-{n}.tmp", std::process::id()));
        if let Ok(text) = serde_json::to_string(&(key, value, expires_at)) {
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(tmp, path);
            }
        }
    }
}

impl FileStore {
    /// Runs `f` while holding `<key>.lock`, which every process sharing the folder respects: the file is made with
    /// `create_new`, which only one of them can win. A lock left behind by a crash is broken after 10 seconds.
    fn exclusive<R>(&self, key: &str, f: impl FnOnce() -> R) -> R {
        let _guard = self.lock.lock();
        let _ = std::fs::create_dir_all(&self.dir);
        let lock = self.path(key).with_extension("lock");
        let started = std::time::Instant::now();
        let held = loop {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&lock) {
                Ok(_) => break true,
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let stale = std::fs::metadata(&lock)
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.elapsed().ok())
                        .is_some_and(|age| age > std::time::Duration::from_secs(10));
                    if stale {
                        let _ = std::fs::remove_file(&lock);
                    } else if started.elapsed() > std::time::Duration::from_secs(5) {
                        break false;
                    } else {
                        std::thread::sleep(std::time::Duration::from_millis(2));
                    }
                }
                // Can't make lock files here (read-only folder?): fall back to the in-process lock alone.
                Err(_) => break false,
            }
        };
        let result = f();
        if held {
            let _ = std::fs::remove_file(&lock);
        }
        result
    }
}

impl Store for FileStore {
    fn get(&self, key: &str) -> Option<Value> {
        self.read(key).map(|(v, _)| v)
    }

    fn put(&self, key: &str, value: Value, ttl: Seconds) {
        let _guard = self.lock.lock();
        self.write(key, &value, expires(ttl));
    }

    fn forget(&self, key: &str) -> bool {
        std::fs::remove_file(self.path(key)).is_ok()
    }

    fn flush(&self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }

    fn increment(&self, key: &str, by: i64, ttl: Seconds) -> i64 {
        self.exclusive(key, || {
            let (current, exp) = self.read(key).unwrap_or((Value::from(0), expires(ttl)));
            let n = current.as_i64().unwrap_or(0) + by;
            self.write(key, &Value::from(n), exp);
            n
        })
    }

    fn add(&self, key: &str, value: Value, ttl: Seconds) -> bool {
        self.exclusive(key, || {
            if self.read(key).is_some() {
                return false;
            }
            self.write(key, &value, expires(ttl));
            true
        })
    }
}

enum Backend {
    Local(&'static dyn Store),
    Redis,
}

fn backend() -> Backend {
    static STORE: OnceLock<Option<Box<dyn Store>>> = OnceLock::new();
    let store =
        STORE.get_or_init(|| match rustvel_core::config::get_or("cache.store", "memory".to_string()).as_str() {
            "redis" => None,
            "file" => Some(Box::new(FileStore {
                dir: rustvel_core::base_path().join("storage/framework/cache"),
                lock: Mutex::new(()),
            })),
            _ => Some(Box::new(MemoryStore::default())),
        });
    match store {
        Some(s) => Backend::Local(s.as_ref()),
        None => Backend::Redis,
    }
}

fn prefixed(key: &str) -> String {
    let prefix: String = rustvel_core::config::get_or("cache.prefix", String::new());
    format!("{prefix}{key}")
}

/// Redis keys: `cache:<prefix><key>`, so `flush` only touches the cache.
fn redis_key(key: &str) -> String {
    rustvel_redis::key(&format!("cache:{key}"))
}

fn redis_failed(err: rustvel_redis::RedisError) {
    tracing::error!("cache: redis: {err}");
}

async fn raw_get(key: &str) -> Option<Value> {
    match backend() {
        Backend::Local(store) => store.get(key),
        Backend::Redis => {
            use rustvel_redis::AsyncCommands;
            let mut conn = rustvel_redis::connection().await.map_err(redis_failed).ok()?;
            let text: Option<String> = conn.get(redis_key(key)).await.map_err(redis_failed).ok()?;
            serde_json::from_str(&text?).ok()
        }
    }
}

async fn raw_put(key: &str, value: Value, ttl: Seconds, only_if_missing: bool) -> bool {
    match backend() {
        Backend::Local(store) if only_if_missing => store.add(key, value, ttl),
        Backend::Local(store) => {
            store.put(key, value, ttl);
            true
        }
        Backend::Redis => {
            let Ok(mut conn) = rustvel_redis::connection().await.map_err(redis_failed) else { return false };
            let mut cmd = rustvel_redis::cmd("SET");
            cmd.arg(redis_key(key)).arg(value.to_string());
            if ttl > 0 {
                cmd.arg("EX").arg(ttl);
            }
            if only_if_missing {
                cmd.arg("NX");
            }
            let stored: Option<String> = cmd.query_async(&mut conn).await.map_err(redis_failed).ok().flatten();
            stored.is_some()
        }
    }
}

async fn raw_forget(key: &str) -> bool {
    match backend() {
        Backend::Local(store) => store.forget(key),
        Backend::Redis => {
            use rustvel_redis::AsyncCommands;
            let Ok(mut conn) = rustvel_redis::connection().await.map_err(redis_failed) else { return false };
            let removed: i64 = conn.del(redis_key(key)).await.map_err(redis_failed).unwrap_or(0);
            removed > 0
        }
    }
}

async fn raw_increment(key: &str, by: i64, ttl: Seconds) -> i64 {
    match backend() {
        Backend::Local(store) => store.increment(key, by, ttl),
        Backend::Redis => {
            // INCRBY, and start the expiry with the first hit only.
            let script = rustvel_redis::Script::new(
                "local n = redis.call('INCRBY', KEYS[1], ARGV[1]) \
                 if tonumber(ARGV[2]) > 0 and redis.call('TTL', KEYS[1]) == -1 then redis.call('EXPIRE', KEYS[1], ARGV[2]) end \
                 return n",
            );
            let Ok(mut conn) = rustvel_redis::connection().await.map_err(redis_failed) else { return 0 };
            script.key(redis_key(key)).arg(by).arg(ttl).invoke_async(&mut conn).await.map_err(redis_failed).unwrap_or(0)
        }
    }
}

async fn raw_flush() {
    match backend() {
        Backend::Local(store) => store.flush(),
        Backend::Redis => {
            let Ok(mut conn) = rustvel_redis::connection().await.map_err(redis_failed) else { return };
            let pattern = redis_key("*");
            let mut cursor = 0u64;
            loop {
                let reply: Result<(u64, Vec<String>), _> = rustvel_redis::cmd("SCAN")
                    .arg(cursor)
                    .arg("MATCH")
                    .arg(&pattern)
                    .arg("COUNT")
                    .arg(500)
                    .query_async(&mut conn)
                    .await;
                let Ok((next, keys)) = reply.map_err(redis_failed) else { return };
                if !keys.is_empty() {
                    let _: Result<i64, _> = rustvel_redis::cmd("DEL").arg(&keys).query_async(&mut conn).await;
                }
                if next == 0 {
                    return;
                }
                cursor = next;
            }
        }
    }
}

pub async fn get<T: DeserializeOwned>(key: &str) -> Option<T> {
    serde_json::from_value(raw_get(&prefixed(key)).await?).ok()
}

pub async fn has(key: &str) -> bool {
    raw_get(&prefixed(key)).await.is_some()
}

/// Stores `value` for `ttl` seconds (`0`: until removed).
pub async fn put(key: &str, value: impl Serialize, ttl: Seconds) {
    if let Ok(v) = serde_json::to_value(value) {
        raw_put(&prefixed(key), v, ttl, false).await;
    }
}

pub async fn forever(key: &str, value: impl Serialize) {
    put(key, value, 0).await;
}

/// Stores only when the key isn't there yet. Returns whether it stored.
pub async fn add(key: &str, value: impl Serialize, ttl: Seconds) -> bool {
    match serde_json::to_value(value) {
        Ok(v) => raw_put(&prefixed(key), v, ttl, true).await,
        Err(_) => false,
    }
}

pub async fn forget(key: &str) -> bool {
    raw_forget(&prefixed(key)).await
}

/// Gets and removes.
pub async fn pull<T: DeserializeOwned>(key: &str) -> Option<T> {
    let value = get(key).await;
    forget(key).await;
    value
}

pub async fn flush() {
    raw_flush().await;
}

pub async fn increment(key: &str, by: i64) -> i64 {
    raw_increment(&prefixed(key), by, 0).await
}

pub async fn decrement(key: &str, by: i64) -> i64 {
    raw_increment(&prefixed(key), -by, 0).await
}

/// Counts hits in a window of `ttl` seconds that starts with the first hit. For rate limits.
pub async fn hit(key: &str, ttl: Seconds) -> i64 {
    raw_increment(&prefixed(key), 1, ttl).await
}

/// The cached value, or `make`'s result, stored for `ttl` seconds.
pub async fn remember<T, F, Fut>(key: &str, ttl: Seconds, make: F) -> T
where
    T: Serialize + DeserializeOwned,
    F: FnOnce() -> Fut,
    Fut: Future<Output = T>,
{
    if let Some(found) = get(key).await {
        return found;
    }
    let value = make().await;
    put(key, &value, ttl).await;
    value
}

/// Like [`remember`] for a computation that can fail: errors are returned and nothing is stored.
pub async fn try_remember<T, E, F, Fut>(key: &str, ttl: Seconds, make: F) -> Result<T, E>
where
    T: Serialize + DeserializeOwned,
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    if let Some(found) = get(key).await {
        return Ok(found);
    }
    let value = make().await?;
    put(key, &value, ttl).await;
    Ok(value)
}

/// A lock held for at most `ttl` seconds, so only one process does a job at a time.
///
/// ```ignore
/// if let Some(lock) = cache::lock("reports", 120).await {
///     build_reports().await;
///     lock.release().await;
/// }
/// ```
pub async fn lock(name: &str, ttl: Seconds) -> Option<Lock> {
    let owner = format!("{}-{}", std::process::id(), rustvel_core::time::unix());
    let key = format!("lock:{name}");
    add(&key, &owner, ttl).await.then_some(Lock { key, owner })
}

pub struct Lock {
    key: String,
    owner: String,
}

impl Lock {
    pub async fn release(self) {
        if get::<String>(&self.key).await.as_deref() == Some(self.owner.as_str()) {
            forget(&self.key).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(store: &dyn Store) {
        store.flush();
        assert_eq!(store.get("a"), None);
        store.put("a", Value::from("x"), 0);
        assert_eq!(store.get("a"), Some(Value::from("x")));
        assert!(!store.add("a", Value::from("y"), 0));
        assert!(store.add("b", Value::from("y"), 0));
        assert_eq!(store.increment("n", 2, 0), 2);
        assert_eq!(store.increment("n", 3, 0), 5);
        store.put("old", Value::from(1), 1);
        assert!(store.forget("a"));
        assert!(!store.forget("a"));
    }

    #[test]
    fn memory_store() {
        check(&MemoryStore::default());
    }

    #[test]
    fn file_store() {
        let dir = std::env::temp_dir().join(format!("rustvel-cache-{}", std::process::id()));
        check(&FileStore { dir: dir.clone(), lock: Mutex::new(()) });
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn facade() {
        put("k", vec![1, 2], 60).await;
        assert_eq!(get::<Vec<i32>>("k").await, Some(vec![1, 2]));
        let mut calls = 0;
        let v: i32 = remember("r", 60, || async {
            calls += 1;
            7
        })
        .await;
        assert_eq!((v, calls), (7, 1));
        let again: i32 = remember("r", 60, || async { 8 }).await;
        assert_eq!(again, 7);
        let lock = lock("job", 10).await.unwrap();
        assert!(super::lock("job", 10).await.is_none());
        lock.release().await;
        assert!(super::lock("job", 10).await.is_some());
    }
}
