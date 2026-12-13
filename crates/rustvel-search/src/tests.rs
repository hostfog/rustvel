use std::sync::Mutex;

use axum::http::Method;
use axum::routing::any;
use axum::{Json, Router};
use rustvel_db::{table, Migration, Schema};
use serde::Deserialize;

use serde_json::json;

use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Post {
    id: i64,
    user_id: i64,
    title: String,
    body: String,
}

impl rustvel_db::Events for Post {}

impl Model for Post {
    const TABLE: &'static str = "posts";

    fn key(&self) -> i64 {
        self.id
    }
}

impl Searchable for Post {
    fn searchable_columns() -> &'static [&'static str] {
        &["title", "body"]
    }

    fn filterable() -> &'static [&'static str] {
        &["user_id"]
    }
}

struct Posts;

impl Migration for Posts {
    fn name(&self) -> &'static str {
        "posts"
    }
    fn up(&self, s: &mut Schema) {
        s.create("posts", |t| {
            t.id();
            t.big_integer("user_id");
            t.string("title", 200);
            t.text("body");
        });
    }
    fn down(&self, _: &mut Schema) {}
}

/// A stand-in for Meilisearch, Algolia and Typesense: keeps documents and matches words in them.
async fn fake_engines() -> String {
    static DOCS: Mutex<Vec<Value>> = Mutex::new(Vec::new());
    fn upsert(docs: &mut Vec<Value>, doc: Value) {
        let id = doc["id"].to_string().trim_matches('"').to_string();
        docs.retain(|d| d["id"].to_string().trim_matches('"') != id);
        docs.push(doc);
    }
    fn matching(docs: &[Value], query: &str, filter: Option<(String, String)>) -> Vec<Value> {
        let words: Vec<String> = query.split_whitespace().filter(|w| *w != "*").map(str::to_lowercase).collect();
        docs.iter()
            .rev()
            .filter(|d| words.iter().all(|w| d.to_string().to_lowercase().contains(w)))
            .filter(|d| {
                filter.as_ref().is_none_or(|(c, v)| {
                    let shown = d[c.as_str()].to_string();
                    shown == *v
                })
            })
            .cloned()
            .collect()
    }
    fn param(query: &str, name: &str) -> String {
        query.split('&').find_map(|p| p.strip_prefix(&format!("{name}="))).map(urlencoding).unwrap_or_default()
    }
    fn urlencoding(v: &str) -> String {
        let bytes = v.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                out.push(u8::from_str_radix(std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap(), 16).unwrap());
                i += 3;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        String::from_utf8(out).unwrap()
    }
    async fn handle(method: Method, uri: axum::http::Uri, body: String) -> Json<Value> {
        let path = uri.path().to_string();
        let query = uri.query().unwrap_or("").to_string();
        let mut docs = DOCS.lock().unwrap();
        let json: Value = serde_json::from_str(&body).unwrap_or_default();
        let filter_pair =
            |f: &str, sep: &str| f.split_once(sep).map(|(c, v)| (c.trim().to_string(), v.trim().to_string()));
        // Meilisearch
        if path.ends_with("/search") && method == Method::POST {
            let filter = json["filter"].as_str().filter(|f| !f.is_empty()).and_then(|f| filter_pair(f, "="));
            let hits: Vec<Value> = matching(&docs, json["q"].as_str().unwrap_or(""), filter)
                .iter()
                .map(|d| json!({ "id": d["id"] }))
                .collect();
            return Json(json!({ "hits": hits, "estimatedTotalHits": hits.len() }));
        }
        // Algolia
        if path.ends_with("/query") {
            let params = json["params"].as_str().unwrap_or("").to_string();
            let filter = Some(param(&params, "filters")).filter(|f| !f.is_empty()).and_then(|f| filter_pair(&f, ":"));
            let hits: Vec<Value> = matching(&docs, &param(&params, "query"), filter)
                .iter()
                .map(|d| json!({ "objectID": d["objectID"] }))
                .collect();
            return Json(json!({ "hits": hits, "nbHits": hits.len() }));
        }
        if path.ends_with("/batch") {
            for r in json["requests"].as_array().cloned().unwrap_or_default() {
                let mut doc = r["body"].clone();
                doc["id"] = doc["objectID"].clone();
                upsert(&mut docs, doc);
            }
            return Json(json!({ "taskID": 1 }));
        }
        // Typesense
        if path.ends_with("/documents/search") {
            let filter = Some(param(&query, "filter_by")).filter(|f| !f.is_empty()).and_then(|f| filter_pair(&f, ":="));
            let hits: Vec<Value> = matching(&docs, &param(&query, "q"), filter)
                .iter()
                .map(|d| json!({ "document": { "id": d["id"] } }))
                .collect();
            return Json(json!({ "hits": hits, "found": hits.len() }));
        }
        if path.ends_with("/documents/import") {
            for line in body.lines() {
                upsert(&mut docs, serde_json::from_str(line).unwrap());
            }
            return Json(json!({}));
        }
        match method.as_str() {
            "POST" if path.ends_with("/documents") => {
                for doc in json.as_array().cloned().unwrap_or_default() {
                    upsert(&mut docs, doc);
                }
            }
            "POST" if path.ends_with("/clear") => docs.clear(),
            "DELETE"
                if path.ends_with("/documents")
                    || path.starts_with("/collections/") && path.matches('/').count() == 2 =>
            {
                docs.clear()
            }
            "DELETE" => {
                let id = path.rsplit('/').next().unwrap().to_string();
                docs.retain(|d| d["id"].to_string().trim_matches('"') != id);
            }
            _ => {}
        }
        Json(json!({ "ok": true }))
    }
    let app = Router::new().fallback(any(handle));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

#[tokio::test]
async fn database_and_meilisearch_drivers() {
    rustvel_db::connect("sqlite::memory:").await.unwrap();
    rustvel_db::migrate::run(&[Box::new(Posts)]).await.unwrap();
    for (user, title, body) in [
        (1, "Rust web apps", "Axum and Tokio"),
        (2, "Gardening", "Tomatoes in spring"),
        (1, "Async Rust", "Futures explained"),
    ] {
        Post::create(json!({ "user_id": user, "title": title, "body": body })).await.unwrap();
    }

    rustvel_core::config::set(rustvel_core::Config::from_sections([("search", "driver = \"database\"")]));
    let found = search::<Post>("rust").get().await.unwrap();
    assert_eq!(found.iter().map(|p| p.id).collect::<Vec<_>>(), [1, 3]);
    assert_eq!(search::<Post>("rust tokio").get().await.unwrap().len(), 1, "every word must match");
    assert_eq!(search::<Post>("rust").where_("user_id", 2).get().await.unwrap().len(), 0);
    let page = search::<Post>("").paginate(2, 2).await.unwrap();
    assert_eq!((page.total, page.data.len(), page.last_page), (3, 1, 2));
    assert!(search::<Post>("x").where_("title", "y").get().await.is_err(), "only filterable columns");

    let host = fake_engines().await;
    for engine in ["meilisearch", "algolia", "typesense"] {
        rustvel_core::config::set(rustvel_core::Config::from_sections([(
            "search",
            format!("driver = \"{engine}\"\n[meilisearch]\nhost = \"{host}\"\n[algolia]\nid = \"app\"\nhost = \"{host}\"\n[typesense]\nhost = \"{host}\"").as_str(),
        )]));
        flush::<Post>().await.unwrap();
        assert_eq!(import::<Post>().await.unwrap(), 3, "{engine}");
        let found = search::<Post>("rust").get().await.unwrap();
        assert_eq!(found.iter().map(|p| p.id).collect::<Vec<_>>(), [3, 1], "{engine}: the engine's order");
        assert_eq!(search::<Post>("rust").where_("user_id", 1).first().await.unwrap().unwrap().id, 3, "{engine}");
        assert_eq!(search::<Post>("rust").where_("user_id", 2).get().await.unwrap().len(), 0, "{engine}");

        let gardening = Post::find(2).await.unwrap().unwrap();
        remove(&gardening).await.unwrap();
        assert!(search::<Post>("tomatoes").get().await.unwrap().is_empty(), "{engine}");
        index(&gardening).await.unwrap();
        assert_eq!(search::<Post>("tomatoes").get().await.unwrap().len(), 1, "{engine}");
    }

    register::<Post>();
    assert_eq!(import_registered(Some("posts")).await.unwrap(), [("posts".to_string(), 3)]);
    flush::<Post>().await.unwrap();
    assert!(search::<Post>("rust").get().await.unwrap().is_empty());
    assert_eq!(table("posts").count().await.unwrap(), 3);
}
