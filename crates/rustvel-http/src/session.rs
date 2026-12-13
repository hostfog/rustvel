//! Sessions, flash data and the CSRF token, for routes added with `App::web`.
//!
//! `config/session.toml`:
//!
//! ```toml
//! driver = "file"      # file, cookie, redis or memory
//! lifetime = 120       # minutes
//! cookie = "rustvel_session"
//! secure = false       # true when the site is HTTPS only
//! ```

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};
use std::{fs, io};

use axum::extract::Request;
use axum::http::header;
use axum::middleware::Next;
use axum::response::Response;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::context;
use crate::cookie::{self, Cookie};

const FLASH: &str = "_flash";
const TOKEN: &str = "_token";

/// The visitor's session. Cheap to clone: clones share the same data.
#[derive(Clone)]
pub struct Session(Arc<Mutex<State>>);

struct State {
    id: String,
    data: Map<String, Value>,
    old_id: Option<String>,
}

impl Session {
    fn new(id: String, data: Map<String, Value>) -> Self {
        Self(Arc::new(Mutex::new(State { id, data, old_id: None })))
    }

    /// A session that isn't saved anywhere, for code running outside a web request.
    pub fn detached() -> Self {
        Self::new(rustvel_crypto::random_string(40), Map::new())
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn id(&self) -> String {
        self.state().id.clone()
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        serde_json::from_value(self.state().data.get(key)?.clone()).ok()
    }

    pub fn has(&self, key: &str) -> bool {
        self.state().data.get(key).is_some_and(|v| !v.is_null())
    }

    pub fn put(&self, key: &str, value: impl Serialize) {
        let value = serde_json::to_value(value).unwrap_or(Value::Null);
        let mut state = self.state();
        state.data.insert(key.to_string(), value);
    }

    pub fn forget(&self, key: &str) {
        self.state().data.remove(key);
    }

    /// Gets a value and removes it.
    pub fn pull<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let value = self.get(key);
        self.forget(key);
        value
    }

    /// Everything in the session, the framework's own keys included.
    pub fn all(&self) -> Map<String, Value> {
        self.state().data.clone()
    }

    /// Keeps a value for the next request only, like a "Post saved" message.
    pub fn flash(&self, key: &str, value: impl Serialize) {
        self.put(key, value);
        let mut state = self.state();
        let flash = state.data.entry(FLASH).or_insert_with(|| serde_json::json!({"new": [], "old": []}));
        if let Some(new) = flash.get_mut("new").and_then(Value::as_array_mut) {
            if !new.iter().any(|k| k == key) {
                new.push(key.into());
            }
        }
        if let Some(old) = flash.get_mut("old").and_then(Value::as_array_mut) {
            old.retain(|k| k != key);
        }
    }

    /// Removes everything except the CSRF token.
    pub fn flush(&self) {
        let mut state = self.state();
        let token = state.data.remove(TOKEN);
        state.data.clear();
        if let Some(token) = token {
            state.data.insert(TOKEN.into(), token);
        }
    }

    /// Gives the session a new id, keeping its data. Call it on sign-in so a stolen id from before is worthless.
    pub fn regenerate(&self) {
        let mut state = self.state();
        let old = std::mem::replace(&mut state.id, rustvel_crypto::random_string(40));
        state.old_id.get_or_insert(old);
    }

    /// Empties the session and gives it a new id and CSRF token. Call it on sign-out.
    pub fn invalidate(&self) {
        self.flush();
        self.state().data.remove(TOKEN);
        self.regenerate();
        self.token();
    }

    /// The CSRF token, made on first use.
    pub fn token(&self) -> String {
        if let Some(token) = self.get::<String>(TOKEN) {
            return token;
        }
        let token = rustvel_crypto::random_string(40);
        self.put(TOKEN, &token);
        token
    }

    pub fn regenerate_token(&self) -> String {
        let token = rustvel_crypto::random_string(40);
        self.put(TOKEN, &token);
        token
    }

    /// Ends this request's flash cycle: last request's flash data goes, this request's stays for one more.
    fn age_flash(&self) {
        let mut state = self.state();
        let Some(flash) = state.data.remove(FLASH) else { return };
        let list = |k: &str| flash.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
        let (new, old) = (list("new"), list("old"));
        for key in old.iter().filter_map(Value::as_str) {
            state.data.remove(key);
        }
        if !new.is_empty() {
            state.data.insert(FLASH.into(), serde_json::json!({"new": [], "old": new}));
        }
    }
}

/// The current request's session. Outside a web route it's a detached one that's never saved.
pub fn session() -> Session {
    context::current().and_then(|c| c.session).unwrap_or_else(|| {
        tracing::warn!("session() used outside a web route: changes won't be saved");
        Session::detached()
    })
}

/// The value a field had in the form that failed validation, for refilling it.
pub fn old(field: &str) -> Option<String> {
    let input: Map<String, Value> = context::current()?.session?.get("_old_input")?;
    match input.get(field)? {
        Value::String(s) => Some(s.clone()),
        Value::Null => None,
        other => Some(other.to_string()),
    }
}

/// The validation errors from the last request, empty when there were none.
pub fn errors() -> rustvel_validate::Errors {
    context::current().and_then(|c| c.session).and_then(|s| s.get("errors")).unwrap_or_default()
}

/// The CSRF token for a form: `<input type="hidden" name="_token" value="...">`.
pub fn csrf_token() -> String {
    session().token()
}

trait Store: Send + Sync {
    fn load(&self, id: &str) -> Option<Map<String, Value>>;
    fn save(&self, id: &str, data: &Map<String, Value>) -> io::Result<()>;
    fn destroy(&self, id: &str);
}

type Saved = (Map<String, Value>, SystemTime);

#[derive(Default)]
struct MemoryStore(Mutex<HashMap<String, Saved>>);

impl Store for MemoryStore {
    fn load(&self, id: &str) -> Option<Map<String, Value>> {
        let map = self.0.lock().ok()?;
        let (data, saved) = map.get(id)?;
        (saved.elapsed().ok()? < lifetime()).then(|| data.clone())
    }

    fn save(&self, id: &str, data: &Map<String, Value>) -> io::Result<()> {
        let mut map = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 10_000 {
            map.retain(|_, (_, saved)| saved.elapsed().is_ok_and(|age| age < lifetime()));
        }
        map.insert(id.to_string(), (data.clone(), SystemTime::now()));
        Ok(())
    }

    fn destroy(&self, id: &str) {
        if let Ok(mut map) = self.0.lock() {
            map.remove(id);
        }
    }
}

struct FileStore(PathBuf);

impl FileStore {
    fn path(&self, id: &str) -> Option<PathBuf> {
        id.chars().all(|c| c.is_ascii_alphanumeric()).then(|| self.0.join(id))
    }

    fn sweep(&self) {
        let Ok(entries) = fs::read_dir(&self.0) else { return };
        for entry in entries.flatten() {
            let old = entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
            if old.is_some_and(|age| age > lifetime()) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

impl Store for FileStore {
    fn load(&self, id: &str) -> Option<Map<String, Value>> {
        let path = self.path(id)?;
        let age = fs::metadata(&path).and_then(|m| m.modified()).ok()?.elapsed().ok()?;
        if age > lifetime() {
            let _ = fs::remove_file(path);
            return None;
        }
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    fn save(&self, id: &str, data: &Map<String, Value>) -> io::Result<()> {
        let path = self.path(id).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "bad session id"))?;
        fs::create_dir_all(&self.0)?;
        let tmp = path.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec(data)?)?;
        fs::rename(tmp, path)?;
        if rand_percent() < 2 {
            self.sweep();
        }
        Ok(())
    }

    fn destroy(&self, id: &str) {
        if let Some(path) = self.path(id) {
            let _ = fs::remove_file(path);
        }
    }
}

fn rand_percent() -> u32 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.subsec_nanos() % 100).unwrap_or(0)
}

fn lifetime() -> Duration {
    Duration::from_secs(rustvel_core::config::get_or("session.lifetime", 120u64) * 60)
}

fn driver() -> String {
    rustvel_core::config::get_or("session.driver", "file".to_string())
}

fn store() -> &'static dyn Store {
    static STORE: OnceLock<Box<dyn Store>> = OnceLock::new();
    STORE
        .get_or_init(|| match driver().as_str() {
            "memory" | "array" | "cookie" | "redis" => Box::new(MemoryStore::default()),
            _ => Box::new(FileStore(rustvel_core::base_path().join("storage/framework/sessions"))),
        })
        .as_ref()
}

fn redis_key(id: &str) -> String {
    rustvel_redis::key(&format!("session:{id}"))
}

async fn load(id: &str) -> Option<Map<String, Value>> {
    if driver() != "redis" {
        return store().load(id);
    }
    use rustvel_redis::AsyncCommands;
    let mut conn = rustvel_redis::connection().await.map_err(|e| tracing::error!("session: redis: {e}")).ok()?;
    let text: Option<String> = conn.get(redis_key(id)).await.ok()?;
    serde_json::from_str(&text?).ok()
}

async fn save(id: &str, data: &Map<String, Value>) -> io::Result<()> {
    if driver() != "redis" {
        return store().save(id, data);
    }
    use rustvel_redis::AsyncCommands;
    let mut conn = rustvel_redis::connection().await.map_err(io::Error::other)?;
    let _: () = conn
        .set_ex(redis_key(id), serde_json::to_string(data)?, lifetime().as_secs())
        .await
        .map_err(io::Error::other)?;
    Ok(())
}

async fn destroy(id: &str) {
    if driver() != "redis" {
        return store().destroy(id);
    }
    use rustvel_redis::AsyncCommands;
    if let Ok(mut conn) = rustvel_redis::connection().await {
        let _: Result<i64, _> = conn.del(redis_key(id)).await;
    }
}

fn cookie_name() -> String {
    rustvel_core::config::get_or("session.cookie", "rustvel_session".to_string())
}

/// Starts the session before the handler and saves it after.
pub async fn middleware(req: Request, next: Next) -> Response {
    let name = cookie_name();
    let sent = req.headers().get(header::COOKIE).and_then(|v| v.to_str().ok()).and_then(|h| cookie::find(h, &name));
    let by_cookie = driver() == "cookie";

    let plain = sent.and_then(rustvel_crypto::decrypt_string);
    let loaded = match plain {
        Some(plain) if by_cookie => serde_json::from_str::<Map<String, Value>>(&plain)
            .ok()
            .map(|data| Session::new(rustvel_crypto::random_string(40), data)),
        Some(id) => load(&id).await.map(|data| Session::new(id, data)),
        None => None,
    };
    let session = loaded.unwrap_or_else(Session::detached);

    let mut ctx = context::current().unwrap_or_default();
    ctx.session = Some(session.clone());
    let mut res = context::scope(ctx, next.run(req)).await;

    session.age_flash();
    let (id, old_id, data) = {
        let state = session.state();
        (state.id.clone(), state.old_id.clone(), state.data.clone())
    };
    let value = if by_cookie {
        let json = serde_json::to_string(&data).unwrap_or_default();
        if json.len() > 3000 {
            tracing::warn!(
                "the session is {} bytes; the cookie driver may go past the browser's 4 KB limit",
                json.len()
            );
        }
        rustvel_crypto::encrypt_string(&json)
    } else {
        if let Some(old) = &old_id {
            destroy(old).await;
        }
        if let Err(err) = save(&id, &data).await {
            tracing::error!("couldn't save the session: {err}");
        }
        rustvel_crypto::encrypt_string(&id)
    };
    let minutes = lifetime().as_secs() as i64 / 60;
    if let Ok(v) = Cookie::new(name, value).minutes(minutes).to_header().parse() {
        res.headers_mut().append(header::SET_COOKIE, v);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flash_lasts_one_more_request() {
        let s = Session::detached();
        s.flash("status", "Saved");
        s.age_flash(); // end of the request that set it
        assert_eq!(s.get::<String>("status").as_deref(), Some("Saved"));
        s.age_flash(); // end of the next request
        assert_eq!(s.get::<String>("status"), None);
    }

    #[test]
    fn invalidate_keeps_nothing() {
        let s = Session::detached();
        s.put("user", 1);
        let token = s.token();
        let id = s.id();
        s.invalidate();
        assert!(!s.has("user"));
        assert_ne!(s.token(), token);
        assert_ne!(s.id(), id);
    }

    #[test]
    fn file_store_rejects_odd_ids() {
        let store = FileStore(std::env::temp_dir().join("rustvel-sessions-test"));
        assert!(store.save("../etc", &Map::new()).is_err());
        store.save("abc123", &Map::from_iter([("a".to_string(), Value::from(1))])).unwrap();
        assert_eq!(store.load("abc123").unwrap()["a"], 1);
        store.destroy("abc123");
        assert!(store.load("abc123").is_none());
    }
}
