use std::collections::HashMap;

use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, FromRequest, FromRequestParts, RawPathParams};
use axum::http::{header, HeaderMap, Method, Uri};
use bytes::Bytes;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::session::Session;
use crate::upload::UploadedFile;
use crate::{context, cookie, Error};

/// The largest body read: `app.body_limit` in bytes, 10 MB by default (uploads included).
pub fn body_limit() -> usize {
    rustvel_core::config::get_or("app.body_limit", 10 * 1024 * 1024)
}

/// The incoming request, with the route parameters and the whole body read.
///
/// ```ignore
/// async fn show(req: Request) -> Result {
///     let id = req.param("post").unwrap_or_default();
///     let tab = req.input("tab").unwrap_or("info".into());
///     ...
/// }
/// ```
#[derive(Debug, Clone)]
pub struct Request {
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    params: HashMap<String, String>,
    body: Bytes,
    peer: Option<SocketAddr>,
    multipart: Vec<(String, String)>,
    files: Vec<UploadedFile>,
}

impl Request {
    pub fn new(method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Self {
        Self {
            method,
            uri,
            headers,
            params: HashMap::new(),
            body,
            peer: None,
            multipart: Vec::new(),
            files: Vec::new(),
        }
    }

    pub fn method(&self) -> &Method {
        &self.method
    }

    pub fn uri(&self) -> &Uri {
        &self.uri
    }

    pub fn path(&self) -> &str {
        self.uri.path()
    }

    pub fn headers(&self) -> &HeaderMap {
        &self.headers
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name)?.to_str().ok()
    }

    pub fn body(&self) -> &Bytes {
        &self.body
    }

    /// A route parameter: `{post}` in `/posts/{post}`.
    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.get(name).map(String::as_str)
    }

    /// A query-string value: `?page=2`.
    pub fn query(&self, name: &str) -> Option<String> {
        let query = self.uri.query()?;
        serde_urlencoded::from_str::<Vec<(String, String)>>(query)
            .ok()?
            .into_iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    }

    /// A value from the form or JSON body, falling back to the query string.
    pub fn input(&self, name: &str) -> Option<String> {
        self.body_value(name).or_else(|| self.query(name))
    }

    /// Whether `name` was sent at all, in the body or the query string.
    pub fn has(&self, name: &str) -> bool {
        self.input(name).is_some()
    }

    /// The JSON body as `T`. A bad body answers 422.
    pub fn json<T: DeserializeOwned>(&self) -> Result<T, Error> {
        serde_json::from_slice(&self.body).map_err(|err| Error::new(422, err.to_string()))
    }

    /// The form body as `T`. A bad body answers 422.
    pub fn form<T: DeserializeOwned>(&self) -> Result<T, Error> {
        serde_urlencoded::from_bytes(&self.body).map_err(|err| Error::new(422, err.to_string()))
    }

    /// Whether the client asked for JSON, so errors and redirects can answer in kind.
    pub fn wants_json(&self) -> bool {
        self.header("accept").is_some_and(|accept| accept.contains("json")) || self.is_json()
    }

    pub fn is_json(&self) -> bool {
        self.header(header::CONTENT_TYPE.as_str()).is_some_and(|ct| ct.contains("json"))
    }

    /// Every input value: the query string, then the form or JSON body on top. `tags[]=a&tags[]=b` becomes a list.
    pub fn all(&self) -> Map<String, Value> {
        let mut all = Map::new();
        if let Some(query) = self.uri.query() {
            add_pairs(&mut all, serde_urlencoded::from_str(query).unwrap_or_default());
        }
        if self.is_json() {
            if let Ok(Value::Object(body)) = serde_json::from_slice::<Value>(&self.body) {
                // Files never come in JSON: a value shaped like one is a forgery aimed at the `file` rules.
                all.extend(body.into_iter().filter(|(_, v)| v.get("_file").is_none()));
            }
        } else if self.is_multipart() {
            add_pairs(&mut all, self.multipart.clone());
            for file in &self.files {
                all.insert(file.field.clone(), file.info());
            }
        } else if !self.body.is_empty() {
            add_pairs(&mut all, serde_urlencoded::from_bytes(&self.body).unwrap_or_default());
        }
        all
    }

    /// The file sent in a form field: `<input type="file" name="avatar">`.
    pub fn file(&self, field: &str) -> Option<&UploadedFile> {
        self.files.iter().find(|f| f.field == field)
    }

    /// Every file sent, for `<input type="file" name="photos[]" multiple>` and the like.
    pub fn files(&self, field: &str) -> Vec<&UploadedFile> {
        let list = format!("{field}[]");
        self.files.iter().filter(|f| f.field == field || f.field == list).collect()
    }

    pub fn has_file(&self, field: &str) -> bool {
        self.file(field).is_some()
    }

    fn is_multipart(&self) -> bool {
        self.header(header::CONTENT_TYPE.as_str()).is_some_and(|ct| ct.starts_with("multipart/form-data"))
    }

    /// Only these input fields.
    pub fn only(&self, fields: &[&str]) -> Map<String, Value> {
        let mut all = self.all();
        all.retain(|k, _| fields.contains(&k.as_str()));
        all
    }

    /// Validates the input against `T`'s rules and returns it as `T`. On failure a browser goes back to the form
    /// with the errors; an API client gets a 422.
    ///
    /// ```ignore
    /// let post: StorePost = req.validate().await?;
    /// ```
    pub async fn validate<T: rustvel_validate::Validate + DeserializeOwned>(&self) -> Result<T, Error> {
        let rules = T::rules();
        let messages = T::messages();
        let valid = self.check(&rules, &messages).await?;
        serde_json::from_value(Value::Object(valid))
            .map_err(|err| Error::new(422, format!("The data couldn't be read: {err}")))
    }

    /// Validates against rules given here, returning just the validated fields.
    ///
    /// ```ignore
    /// let data = req.validate_with(&[("email", "required|email|unique:users,email")]).await?;
    /// ```
    pub async fn validate_with(&self, rules: &[(&str, &str)]) -> Result<Map<String, Value>, Error> {
        self.check(rules, &[]).await
    }

    async fn check(&self, rules: &[(&str, &str)], messages: &[(&str, &str)]) -> Result<Map<String, Value>, Error> {
        let input = self.all();
        let (valid, mut errors) = match rustvel_validate::validate_with(&input, rules, messages) {
            Ok(valid) => (valid, rustvel_validate::Errors::default()),
            Err(errors) => (Map::new(), errors),
        };
        for (field, rule, args) in rustvel_validate::database_rules(rules) {
            let Some(value) = input.get(&field).filter(|v| !v.is_null() && v.as_str() != Some("")) else { continue };
            if errors.has(&field) {
                continue;
            }
            let table = args.first().cloned().unwrap_or_default();
            let column = args.get(1).cloned().unwrap_or_else(|| field.clone());
            let mut query = rustvel_db::table(&table).where_(&column, value);
            if rule == "unique" {
                if let Some(except) = args.get(2).filter(|e| !e.is_empty() && e.as_str() != "NULL") {
                    let id_column = args.get(3).cloned().unwrap_or_else(|| "id".into());
                    query = query.where_not(&id_column, except);
                }
            }
            let found = query.exists().await.map_err(|e| Error::Internal(Box::new(e)))?;
            match rule.as_str() {
                "unique" if found => errors.add(
                    &field,
                    rustvel_validate::message_for(&field, "unique", "The :attribute has already been taken.", messages),
                ),
                "exists" if !found => errors.add(
                    &field,
                    rustvel_validate::message_for(&field, "exists", "The selected :attribute is invalid.", messages),
                ),
                _ => {}
            }
        }
        if errors.is_empty() {
            Ok(valid)
        } else {
            Err(Error::Validation { errors, input })
        }
    }

    /// The model named in the route: on `/posts/{post}`,
    /// `req.model::<Post>().await?` finds the post or answers 404. The parameter is the model's table in the
    /// singular (`post`), else `id`, else the last one.
    pub async fn model<M: rustvel_db::Model>(&self) -> Result<M, Error> {
        let name = singular(M::TABLE);
        let raw = self
            .param(&name)
            .or_else(|| self.param("id"))
            .or_else(|| self.params.values().next().map(String::as_str).filter(|_| self.params.len() == 1));
        let id: i64 = raw.and_then(|v| v.parse().ok()).ok_or_else(|| Error::status(404))?;
        M::find_or_fail(id).await.map_err(|e| Error::Internal(Box::new(e)))
    }

    /// A cookie's value as the browser sent it.
    pub fn cookie(&self, name: &str) -> Option<String> {
        let header = self.header(header::COOKIE.as_str())?;
        cookie::find(header, name).map(cookie::decode_value)
    }

    /// A cookie made with `Cookie::encrypted()`, decrypted. `None` if it was changed or isn't there.
    pub fn encrypted_cookie(&self, name: &str) -> Option<String> {
        rustvel_crypto::decrypt_string(&self.cookie(name)?)
    }

    /// The session, on routes added with `App::web`.
    pub fn session(&self) -> Session {
        crate::session::session()
    }

    /// The client's IP address. Behind a proxy, set `app.trust_proxy = true` to read `X-Forwarded-For`.
    pub fn ip(&self) -> Option<IpAddr> {
        client_ip(&self.headers, self.peer.map(|p| p.ip()))
    }

    /// Where the browser came from, for "back" links.
    pub fn previous_url(&self) -> String {
        context::current().map(|c| c.back).unwrap_or_else(|| "/".into())
    }

    pub fn with_param(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.params.insert(name.into(), value.into());
        self
    }

    fn body_value(&self, name: &str) -> Option<String> {
        if self.body.is_empty() {
            return None;
        }
        if self.is_multipart() {
            return self.multipart.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        }
        if self.is_json() {
            return match serde_json::from_slice::<Value>(&self.body).ok()?.get(name)? {
                Value::String(s) => Some(s.clone()),
                Value::Null => None,
                other => Some(other.to_string()),
            };
        }
        serde_urlencoded::from_bytes::<Vec<(String, String)>>(&self.body)
            .ok()?
            .into_iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value)
    }
}

impl<S: Send + Sync> FromRequest<S> for Request {
    type Rejection = Error;

    async fn from_request(req: axum::extract::Request, state: &S) -> Result<Self, Self::Rejection> {
        let (mut parts, body) = req.into_parts();
        let params = match RawPathParams::from_request_parts(&mut parts, state).await {
            Ok(raw) => raw.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            Err(_) => HashMap::new(),
        };
        let limit = body_limit();
        let body = axum::body::to_bytes(body, limit).await.map_err(|_| Error::status(413))?;
        let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0);
        let content_type =
            parts.headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        let (multipart, files) = if content_type.starts_with("multipart/form-data") {
            crate::upload::parse(body.clone(), &content_type).await
        } else {
            (Vec::new(), Vec::new())
        };
        let req =
            Self { method: parts.method, uri: parts.uri, headers: parts.headers, params, body, peer, multipart, files };
        if let Some(ctx) = context::current() {
            ctx.remember_input(req.all());
        }
        Ok(req)
    }
}

/// `posts` → `post`, `categories` → `category`.
fn singular(table: &str) -> String {
    let last = table.rsplit('_').next().unwrap_or(table);
    let one = if let Some(stem) = last.strip_suffix("ies") {
        format!("{stem}y")
    } else if let Some(stem) = last.strip_suffix("sses").or_else(|| last.strip_suffix("xes")) {
        format!("{stem}{}", if last.ends_with("sses") { "ss" } else { "x" })
    } else if last.ends_with("ss") {
        last.to_string()
    } else {
        last.strip_suffix('s').unwrap_or(last).to_string()
    };
    match table.rsplit_once('_') {
        Some((head, _)) => format!("{head}_{one}"),
        None => one,
    }
}

fn add_pairs(map: &mut Map<String, Value>, pairs: Vec<(String, String)>) {
    for (key, value) in pairs {
        match key.strip_suffix("[]") {
            Some(list) => match map.entry(list).or_insert_with(|| Value::Array(Vec::new())) {
                Value::Array(items) => items.push(value.into()),
                other => *other = Value::Array(vec![value.into()]),
            },
            None => {
                map.insert(key, value.into());
            }
        }
    }
}

/// The client's address: the connection's, or behind a trusted proxy (`app.trust_proxy = true`) the last
/// `X-Forwarded-For` entry. Proxies append the address they saw, so earlier entries are whatever the client sent.
pub fn client_ip(headers: &HeaderMap, peer: Option<IpAddr>) -> Option<IpAddr> {
    if rustvel_core::config::get_or("app.trust_proxy", false) {
        let forwarded = headers.get("x-forwarded-for").and_then(|h| h.to_str().ok());
        if let Some(ip) = forwarded.and_then(|h| h.rsplit(',').next()).and_then(|ip| ip.trim().parse().ok()) {
            return Some(ip);
        }
    }
    peer
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(content_type: &str, uri: &str, body: &'static str) -> Request {
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, content_type.parse().unwrap());
        Request::new(Method::POST, uri.parse().unwrap(), headers, Bytes::from_static(body.as_bytes()))
    }

    #[test]
    fn reads_form_input_then_query() {
        let req = request("application/x-www-form-urlencoded", "/posts?page=2&title=q", "title=Hello+world");
        assert_eq!(req.input("title").as_deref(), Some("Hello world"));
        assert_eq!(req.input("page").as_deref(), Some("2"));
        assert_eq!(req.input("missing"), None);
        assert!(req.has("page"));
    }

    #[test]
    fn reads_json_input() {
        let req = request("application/json", "/posts", r#"{"title":"Hi","votes":3,"draft":null}"#);
        assert_eq!(req.input("title").as_deref(), Some("Hi"));
        assert_eq!(req.input("votes").as_deref(), Some("3"));
        assert_eq!(req.input("draft"), None);
        assert!(req.wants_json());
    }

    #[test]
    fn all_merges_query_and_body() {
        let req = request("application/x-www-form-urlencoded", "/p?page=2&title=q", "title=Hi&tags[]=a&tags[]=b");
        let all = req.all();
        assert_eq!(all["title"], "Hi");
        assert_eq!(all["page"], "2");
        assert_eq!(all["tags"], serde_json::json!(["a", "b"]));
        assert_eq!(req.only(&["page"]).len(), 1);
    }

    #[tokio::test]
    async fn validates() {
        let req = request("application/x-www-form-urlencoded", "/p", "title=");
        let err = req.validate_with(&[("title", "required")]).await.unwrap_err();
        assert_eq!(err.code().as_u16(), 422);
        let req = request("application/x-www-form-urlencoded", "/p", "title=Hi");
        assert_eq!(req.validate_with(&[("title", "required")]).await.unwrap()["title"], "Hi");
    }

    #[test]
    fn singulars() {
        assert_eq!(singular("posts"), "post");
        assert_eq!(singular("blog_posts"), "blog_post");
        assert_eq!(singular("categories"), "category");
    }

    #[tokio::test]
    async fn reads_multipart_forms() {
        let body = "--XX\r\nContent-Disposition: form-data; name=\"title\"\r\n\r\nHello\r\n--XX\r\nContent-Disposition: form-data; name=\"avatar\"; filename=\"Me.PNG\"\r\nContent-Type: image/png\r\n\r\nPNGDATA\r\n--XX--\r\n";
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, "multipart/form-data; boundary=XX".parse().unwrap());
        let http = axum::http::Request::builder()
            .method("POST")
            .uri("/p")
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=XX")
            .body(axum::body::Body::from(body))
            .unwrap();
        let req = Request::from_request(http, &()).await.unwrap();
        assert_eq!(req.input("title").as_deref(), Some("Hello"));
        let file = req.file("avatar").unwrap();
        assert_eq!(
            (file.name.as_str(), file.extension().as_str(), file.size(), file.is_image()),
            ("Me.PNG", "png", 7, true)
        );
        let ok = req
            .validate_with(&[("title", "required"), ("avatar", "required|image|mimes:png,jpg|max:1")])
            .await
            .unwrap();
        assert_eq!(ok["avatar"]["size"], 7);
        let err = req.validate_with(&[("avatar", "mimes:pdf")]).await.unwrap_err();
        assert_eq!(err.code().as_u16(), 422);
    }

    #[test]
    fn bad_json_body_is_422() {
        let req = request("application/json", "/posts", "{nope");
        let err = req.json::<Value>().unwrap_err();
        assert_eq!(err.code().as_u16(), 422);
    }
}
