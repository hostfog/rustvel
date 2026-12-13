//! Rate limiting, translations and maintenance mode.

use std::net::SocketAddr;
use std::path::PathBuf;

use axum::extract::{ConnectInfo, Request};
use axum::http::header;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use rustvel_http::Error;
use rustvel_routing::Middleware;

/// Middleware allowing `max` requests per `minutes` from each client on each route, like `throttle:60,1`.
///
/// ```ignore
/// route::post("/login", login).middleware(throttle(5, 1));
/// ```
pub fn throttle(max: i64, minutes: u64) -> Throttle {
    Throttle { max, minutes: minutes.max(1) }
}

#[derive(Debug, Clone, Copy)]
pub struct Throttle {
    max: i64,
    minutes: u64,
}

impl Middleware for Throttle {
    async fn handle(&self, req: Request, next: Next) -> Response {
        let who = crate::auth::id().map(|id| format!("user:{id}")).unwrap_or_else(|| {
            // Behind a trusted proxy every request comes from the proxy: use the client's address, as `req.ip()` does.
            let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
            rustvel_http::client_ip(req.headers(), peer).map(|ip| ip.to_string()).unwrap_or_default()
        });
        let key = format!("throttle:{who}:{}:{}", req.method(), req.uri().path());
        let window = self.minutes * 60;
        let hits = rustvel_cache::hit(&key, window).await;
        if hits > self.max {
            let mut res = Error::new(429, "Too Many Attempts.").into_response();
            if let Ok(v) = window.to_string().parse() {
                res.headers_mut().insert(header::RETRY_AFTER, v);
            }
            return res;
        }
        let mut res = next.run(req).await;
        let headers = res.headers_mut();
        if let (Ok(limit), Ok(left)) = (self.max.to_string().parse(), (self.max - hits).max(0).to_string().parse()) {
            headers.insert("x-ratelimit-limit", limit);
            headers.insert("x-ratelimit-remaining", left);
        }
        res
    }

    fn name(&self) -> String {
        format!("throttle:{},{}", self.max, self.minutes)
    }
}

/// Translations from `lang/<locale>.toml`.
///
/// `lang/en.toml`:
///
/// ```toml
/// [auth]
/// failed = "These credentials do not match our records."
/// welcome = "Welcome back, :name!"
/// ```
///
/// `__("auth.welcome", &[("name", "Param")])`. A missing key returns the key itself.
///
/// `lang/<locale>.json` holds translations keyed by the English text itself, handy for sentences:
/// `{"Welcome back!": "¡Bienvenido de nuevo!"}` makes `__("Welcome back!", &[])` work in every language.
///
/// Plurals use `trans_choice`, with `|` between the forms:
///
/// ```toml
/// apples = "{0} No apples|{1} One apple|[2,*] :count apples"
/// comments = "comment|comments"
/// ```
pub mod lang {
    use std::collections::HashMap;
    use std::sync::RwLock;

    struct Strings {
        keyed: toml::Table,
        json: HashMap<String, String>,
    }

    static CACHE: RwLock<Option<HashMap<String, Strings>>> = RwLock::new(None);

    /// The locale: the session's `locale` if set, else `app.locale` (`en` by default).
    pub fn locale() -> String {
        rustvel_http::context::current()
            .and_then(|c| c.session)
            .and_then(|s| s.get::<String>("locale"))
            .unwrap_or_else(|| rustvel_core::config::get_or("app.locale", "en".to_string()))
    }

    /// Switches this visitor's language.
    pub fn set_locale(locale: &str) {
        let clean: String = locale.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
        rustvel_http::session::session().put("locale", clean);
    }

    fn lookup(locale: &str, key: &str) -> Option<String> {
        let mut cache = CACHE.write().unwrap_or_else(|e| e.into_inner());
        let all = cache.get_or_insert_with(HashMap::new);
        if !all.contains_key(locale) || rustvel_core::debug() {
            let dir = rustvel_core::base_path().join("lang");
            let keyed = std::fs::read_to_string(dir.join(format!("{locale}.toml")))
                .ok()
                .and_then(|t| t.parse().ok())
                .unwrap_or_default();
            let json = std::fs::read_to_string(dir.join(format!("{locale}.json")))
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default();
            all.insert(locale.to_string(), Strings { keyed, json });
        }
        let strings = all.get(locale)?;
        if let Some(text) = strings.json.get(key) {
            return Some(text.clone());
        }
        let mut value = strings.keyed.get(key.split('.').next()?)?;
        for part in key.split('.').skip(1) {
            value = value.as_table()?.get(part)?;
        }
        value.as_str().map(str::to_string)
    }

    fn find(key: &str) -> String {
        let fallback: String = rustvel_core::config::get_or("app.fallback_locale", "en".to_string());
        lookup(&locale(), key).or_else(|| lookup(&fallback, key)).unwrap_or_else(|| key.to_string())
    }

    /// `:name`, `:Name` and `:NAME` are filled in, matching the placeholder's case.
    fn fill(mut text: String, replace: &[(&str, &str)]) -> String {
        let mut replace = replace.to_vec();
        replace.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
        for (name, value) in replace {
            let mut capital = name.chars();
            let upper_first = capital.next().map(|c| c.to_uppercase().collect::<String>() + capital.as_str());
            let mut value_chars = value.chars();
            let value_first = value_chars.next().map(|c| c.to_uppercase().collect::<String>() + value_chars.as_str());
            text = text.replace(&format!(":{}", name.to_uppercase()), &value.to_uppercase());
            if let (Some(n), Some(v)) = (upper_first, value_first) {
                text = text.replace(&format!(":{n}"), &v);
            }
            text = text.replace(&format!(":{name}"), value);
        }
        text
    }

    pub fn trans(key: &str, replace: &[(&str, &str)]) -> String {
        fill(find(key), replace)
    }

    /// The form of `key` for `count`, with `:count` filled in.
    pub fn trans_choice(key: &str, count: i64, replace: &[(&str, &str)]) -> String {
        let line = find(key);
        let count_text = count.to_string();
        let mut replace = replace.to_vec();
        replace.push(("count", &count_text));
        fill(choose(&line, count), &replace)
    }

    /// Picks `{0} none|{1} one|[2,*] many`, or `singular|plural` by English rules.
    fn choose(line: &str, count: i64) -> String {
        let forms: Vec<&str> = line.split('|').collect();
        for form in &forms {
            let form = form.trim();
            if let Some(rest) = form.strip_prefix('{') {
                if let Some((n, text)) = rest.split_once('}') {
                    if n.trim().parse::<i64>().ok() == Some(count) {
                        return text.trim().to_string();
                    }
                    continue;
                }
            }
            if let Some(rest) = form.strip_prefix('[') {
                if let Some((range, text)) = rest.split_once(']') {
                    let (low, high) = range.split_once(',').unwrap_or((range, range));
                    let fits = |bound: &str, ok: &dyn Fn(i64) -> bool| {
                        bound.trim() == "*" || bound.trim().parse().is_ok_and(ok)
                    };
                    if fits(low, &|l| count >= l) && fits(high, &|h| count <= h) {
                        return text.trim().to_string();
                    }
                }
            }
        }
        let plain: Vec<&str> =
            forms.iter().map(|f| f.trim()).filter(|f| !f.starts_with('{') && !f.starts_with('[')).collect();
        match plain.as_slice() {
            [] => line.to_string(),
            [one] => one.to_string(),
            [one, many, ..] => if count == 1 { one } else { many }.to_string(),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::{choose, fill};

        #[test]
        fn plurals_and_placeholders() {
            let line = "{0} No apples|{1} One apple|[2,9] A few apples|[10,*] :count apples";
            assert_eq!(choose(line, 0), "No apples");
            assert_eq!(choose(line, 1), "One apple");
            assert_eq!(choose(line, 4), "A few apples");
            assert_eq!(choose(line, 40), ":count apples");
            assert_eq!(choose("comment|comments", 1), "comment");
            assert_eq!(choose("comment|comments", 3), "comments");
            assert_eq!(fill(":Name and :NAME and :name".into(), &[("name", "param")]), "Param and PARAM and param");
        }
    }
}

/// `trans_choice("messages.apples", 3, &[])`.
pub fn trans_choice(key: &str, count: i64, replace: &[(&str, &str)]) -> String {
    lang::trans_choice(key, count, replace)
}

/// `__("messages.welcome", &[("name", "Param")])`.
pub fn __(key: &str, replace: &[(&str, &str)]) -> String {
    lang::trans(key, replace)
}

fn down_file() -> PathBuf {
    rustvel_core::base_path().join("storage/framework/down")
}

/// While the app is down (`cargo run -- down`), every request gets a 503, except with `?secret=...` when one was
/// set, which leaves a cookie so the rest of the site works for that browser.
pub(crate) async fn maintenance(req: Request, next: Next) -> Response {
    let Ok(secret) = std::fs::read_to_string(down_file()) else { return next.run(req).await };
    let secret = secret.trim();
    if !secret.is_empty() {
        let cookie = req.headers().get(header::COOKIE).and_then(|v| v.to_str().ok()).unwrap_or("");
        let sent = req.uri().query().is_some_and(|q| q.split('&').any(|p| p == format!("secret={secret}")));
        if cookie.split(';').any(|c| c.trim() == format!("rustvel_bypass={secret}")) {
            return next.run(req).await;
        }
        if sent {
            let mut res = next.run(req).await;
            if let Ok(v) = format!("rustvel_bypass={secret}; Path=/; HttpOnly; SameSite=Lax").parse() {
                res.headers_mut().append(header::SET_COOKIE, v);
            }
            return res;
        }
    }
    Error::new(503, "Service Unavailable").into_response()
}

pub(crate) fn down(secret: Option<&str>) -> std::io::Result<()> {
    let file = down_file();
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(file, secret.unwrap_or(""))
}

pub(crate) fn up() -> std::io::Result<()> {
    match std::fs::remove_file(down_file()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}
