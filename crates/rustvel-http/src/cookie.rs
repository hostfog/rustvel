//! Cookies to send.
//!
//! ```ignore
//! cookie::queue(Cookie::new("theme", "dark").forever());
//! cookie::queue(Cookie::new("cart", id).minutes(30).encrypted());
//! cookie::forget("theme");
//! ```
//!
//! Read them with `req.cookie("theme")`, or `req.encrypted_cookie("cart")` for encrypted ones.

use std::fmt::Write;

#[derive(Debug, Clone)]
pub struct Cookie {
    name: String,
    value: String,
    max_age: Option<i64>,
    path: String,
    domain: Option<String>,
    secure: bool,
    http_only: bool,
    same_site: &'static str,
}

impl Cookie {
    /// A session cookie (gone when the browser closes), HttpOnly, SameSite=Lax, for the whole site.
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            max_age: None,
            path: "/".into(),
            domain: None,
            secure: rustvel_core::config::get_or("session.secure", is_production()),
            http_only: true,
            same_site: "Lax",
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn minutes(mut self, minutes: i64) -> Self {
        self.max_age = Some(minutes * 60);
        self
    }

    /// Five years.
    pub fn forever(self) -> Self {
        self.minutes(5 * 365 * 24 * 60)
    }

    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = path.into();
        self
    }

    pub fn domain(mut self, domain: impl Into<String>) -> Self {
        self.domain = Some(domain.into());
        self
    }

    pub fn secure(mut self, secure: bool) -> Self {
        self.secure = secure;
        self
    }

    /// Lets JavaScript read the cookie. Off by default.
    pub fn readable_by_scripts(mut self) -> Self {
        self.http_only = false;
        self
    }

    /// `Strict`, `Lax` or `None`.
    pub fn same_site(mut self, same_site: &'static str) -> Self {
        self.same_site = same_site;
        self
    }

    /// Encrypts the value with the app key, so the browser can neither read nor change it.
    pub fn encrypted(mut self) -> Self {
        self.value = rustvel_crypto::encrypt_string(&self.value);
        self
    }

    /// The `Set-Cookie` header value.
    pub fn to_header(&self) -> String {
        let mut out = format!("{}={}; Path={}", self.name, self.value, self.path);
        if let Some(age) = self.max_age {
            let _ = write!(out, "; Max-Age={age}");
        }
        if let Some(domain) = &self.domain {
            let _ = write!(out, "; Domain={domain}");
        }
        if self.secure || self.same_site == "None" {
            out.push_str("; Secure");
        }
        if self.http_only {
            out.push_str("; HttpOnly");
        }
        let _ = write!(out, "; SameSite={}", self.same_site);
        out
    }
}

/// Sends `cookie` with this request's response.
pub fn queue(cookie: Cookie) {
    crate::context::queue_cookie(cookie);
}

/// Tells the browser to delete a cookie.
pub fn forget(name: &str) {
    queue(Cookie::new(name, "").minutes(0));
}

/// Finds a cookie in a `Cookie` request header.
pub(crate) fn find<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.split(';').filter_map(|pair| pair.trim().split_once('=')).find(|(n, _)| *n == name).map(|(_, v)| v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_headers() {
        let c = Cookie::new("theme", "dark").minutes(10).same_site("Strict");
        assert_eq!(c.to_header(), "theme=dark; Path=/; Max-Age=600; HttpOnly; SameSite=Strict");
        let c = Cookie::new("x", "1").readable_by_scripts().same_site("None");
        assert_eq!(c.to_header(), "x=1; Path=/; Secure; SameSite=None");
    }

    #[test]
    fn finds_cookies() {
        assert_eq!(find("a=1; theme=dark; b=2", "theme"), Some("dark"));
        assert_eq!(find("a=1", "theme"), None);
    }
}

/// Cookies are `Secure` by default once the app runs in production; `session.secure` overrides either way.
fn is_production() -> bool {
    rustvel_core::config::get_or("app.env", "local".to_string()) == "production"
}
