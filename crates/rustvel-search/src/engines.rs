//! The search engines behind Search: Meilisearch, Algolia and Typesense, over their HTTP APIs.

use std::sync::OnceLock;

use rustvel_db::{Error, Result};
use serde_json::{json, Value};

fn setting(engine: &str, key: &str, default: &str) -> String {
    rustvel_core::config::get_or(&format!("search.{engine}.{key}"), default.to_string())
}

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(reqwest::Client::new)
}

fn engine_error(message: impl std::fmt::Display) -> Error {
    Error::Config(format!("search engine: {message}"))
}

enum Body {
    None,
    Json(Value),
    Text(String),
}

async fn call(engine: &str, method: &str, path: &str, body: Body) -> Result<Value> {
    let (host, headers): (String, Vec<(&str, String)>) = match engine {
        "algolia" => {
            let app = setting("algolia", "id", "");
            (
                setting("algolia", "host", &format!("https://{app}.algolia.net")),
                vec![("x-algolia-application-id", app), ("x-algolia-api-key", setting("algolia", "secret", ""))],
            )
        }
        "typesense" => (
            setting("typesense", "host", "http://127.0.0.1:8108"),
            vec![("x-typesense-api-key", setting("typesense", "key", ""))],
        ),
        _ => {
            let key = setting("meilisearch", "key", "");
            let auth = if key.is_empty() { vec![] } else { vec![("authorization", format!("Bearer {key}"))] };
            (setting("meilisearch", "host", "http://127.0.0.1:7700"), auth)
        }
    };
    let url = format!("{}{path}", host.trim_end_matches('/'));
    let mut request = match method {
        "GET" => client().get(url),
        "PUT" => client().put(url),
        "PATCH" => client().patch(url),
        "DELETE" => client().delete(url),
        _ => client().post(url),
    };
    for (name, value) in headers {
        request = request.header(name, value);
    }
    request = match body {
        Body::None => request,
        Body::Json(value) => request.header("content-type", "application/json").body(value.to_string()),
        Body::Text(text) => request.header("content-type", "text/plain").body(text),
    };
    let res = request.send().await.map_err(engine_error)?;
    let status = res.status();
    let text = res.text().await.unwrap_or_default();
    let reply: Value = serde_json::from_str(&text).unwrap_or(Value::String(text));
    if !status.is_success() {
        return Err(engine_error(format!("{engine} {path} answered {status}: {reply}")));
    }
    Ok(reply)
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The id as the engine wants it: Algolia and Typesense take strings.
fn with_id(mut doc: Value, key: &str, engine: &str) -> Value {
    let id = doc[key].clone();
    match engine {
        "algolia" => doc["objectID"] = Value::String(id.to_string().trim_matches('"').to_string()),
        "typesense" => doc["id"] = Value::String(id.to_string().trim_matches('"').to_string()),
        _ => {}
    }
    doc
}

/// Makes the index ready: filterable fields (and, for Typesense, the collection itself).
pub(crate) async fn prepare(engine: &str, index: &str, filterable: &[&str]) -> Result<()> {
    match engine {
        "algolia" => {
            let facets: Vec<String> = filterable.iter().map(|f| format!("filterOnly({f})")).collect();
            call(
                engine,
                "PUT",
                &format!("/1/indexes/{index}/settings"),
                Body::Json(json!({ "attributesForFaceting": facets })),
            )
            .await?;
        }
        "typesense" => {
            let schema = json!({ "name": index, "fields": [{ "name": ".*", "type": "auto" }] });
            // Already there is fine.
            let _ = call(engine, "POST", "/collections", Body::Json(schema)).await;
        }
        _ => {
            call(
                engine,
                "PUT",
                &format!("/indexes/{index}/settings/filterable-attributes"),
                Body::Json(json!(filterable)),
            )
            .await?;
        }
    }
    Ok(())
}

pub(crate) async fn put(engine: &str, index: &str, key: &str, docs: Vec<Value>) -> Result<()> {
    if docs.is_empty() {
        return Ok(());
    }
    let docs: Vec<Value> = docs.into_iter().map(|d| with_id(d, key, engine)).collect();
    match engine {
        "algolia" => {
            let requests: Vec<Value> =
                docs.into_iter().map(|d| json!({ "action": "updateObject", "body": d })).collect();
            call(engine, "POST", &format!("/1/indexes/{index}/batch"), Body::Json(json!({ "requests": requests })))
                .await?;
        }
        "typesense" => {
            let lines: Vec<String> = docs.iter().map(Value::to_string).collect();
            call(
                engine,
                "POST",
                &format!("/collections/{index}/documents/import?action=upsert"),
                Body::Text(lines.join("\n")),
            )
            .await?;
        }
        _ => {
            call(
                engine,
                "POST",
                &format!("/indexes/{index}/documents?primaryKey={key}"),
                Body::Json(Value::Array(docs)),
            )
            .await?;
        }
    }
    Ok(())
}

pub(crate) async fn delete(engine: &str, index: &str, id: i64) -> Result<()> {
    let path = match engine {
        "algolia" => format!("/1/indexes/{index}/{id}"),
        "typesense" => format!("/collections/{index}/documents/{id}"),
        _ => format!("/indexes/{index}/documents/{id}"),
    };
    match call(engine, "DELETE", &path, Body::None).await {
        // Gone already is fine.
        // Match the status `call` reports, not any "404" (the path holds the id: model 404, 1404...).
        Err(Error::Config(message)) if message.contains(" answered 404 ") => Ok(()),
        other => other.map(|_| ()),
    }
}

pub(crate) async fn flush(engine: &str, index: &str) -> Result<()> {
    match engine {
        "algolia" => {
            call(engine, "POST", &format!("/1/indexes/{index}/clear"), Body::None).await?;
        }
        "typesense" => {
            let _ = call(engine, "DELETE", &format!("/collections/{index}"), Body::None).await;
            prepare(engine, index, &[]).await?;
        }
        _ => {
            call(engine, "DELETE", &format!("/indexes/{index}/documents"), Body::None).await?;
        }
    }
    Ok(())
}

pub(crate) struct Query<'a> {
    pub(crate) index: String,
    pub(crate) key: &'a str,
    pub(crate) text: &'a str,
    pub(crate) filters: &'a [(String, Value)],
    pub(crate) columns: &'a [&'a str],
    pub(crate) limit: u64,
    pub(crate) offset: u64,
}

fn literal(value: &Value) -> String {
    match value {
        Value::String(s) => format!("\"{}\"", s.replace('"', "\\\"")),
        other => other.to_string(),
    }
}

/// The matching ids, in the engine's relevance order, and how many match in all.
pub(crate) async fn search(engine: &str, q: Query<'_>) -> Result<(Vec<i64>, u64)> {
    let id_of = |v: &Value| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok()));
    match engine {
        "algolia" => {
            let filters: Vec<String> = q.filters.iter().map(|(c, v)| format!("{c}:{}", literal(v))).collect();
            let params = format!(
                "query={}&offset={}&length={}&filters={}&attributesToRetrieve=objectID",
                encode(q.text),
                q.offset,
                q.limit,
                encode(&filters.join(" AND "))
            );
            let reply =
                call(engine, "POST", &format!("/1/indexes/{}/query", q.index), Body::Json(json!({ "params": params })))
                    .await?;
            let ids = reply["hits"].as_array().into_iter().flatten().filter_map(|h| id_of(&h["objectID"])).collect();
            Ok((ids, reply["nbHits"].as_u64().unwrap_or(0)))
        }
        "typesense" => {
            let filters: Vec<String> = q.filters.iter().map(|(c, v)| format!("{c}:={}", literal(v))).collect();
            let per_page = q.limit.clamp(1, 250);
            let path = format!(
                "/collections/{}/documents/search?q={}&query_by={}&filter_by={}&per_page={per_page}&page={}&include_fields=id",
                q.index,
                encode(if q.text.is_empty() { "*" } else { q.text }),
                encode(&q.columns.join(",")),
                encode(&filters.join(" && ")),
                q.offset / per_page + 1,
            );
            let reply = call(engine, "GET", &path, Body::None).await?;
            let ids =
                reply["hits"].as_array().into_iter().flatten().filter_map(|h| id_of(&h["document"]["id"])).collect();
            Ok((ids, reply["found"].as_u64().unwrap_or(0)))
        }
        _ => {
            let filters: Vec<String> = q.filters.iter().map(|(c, v)| format!("{c} = {}", literal(v))).collect();
            let reply = call(
                engine,
                "POST",
                &format!("/indexes/{}/search", q.index),
                Body::Json(json!({
                    "q": q.text, "limit": q.limit, "offset": q.offset, "filter": filters.join(" AND "), "attributesToRetrieve": [q.key]
                })),
            )
            .await?;
            let ids = reply["hits"].as_array().into_iter().flatten().filter_map(|h| id_of(&h[q.key])).collect();
            let total = reply["estimatedTotalHits"].as_u64().or(reply["totalHits"].as_u64()).unwrap_or(0);
            Ok((ids, total))
        }
    }
}
