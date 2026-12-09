//! `vite(...)`: the tags for Vite-built assets.
//!
//! While `npm run dev` runs, Vite writes its address to `public/hot` and the tags point at the dev server, with hot
//! reloading. After `npm run build` they point at the hashed files listed in `public/build/.vite/manifest.json`.

use std::collections::HashMap;

use minijinja::value::Value;
use serde::Deserialize;

#[derive(Deserialize)]
struct Chunk {
    file: String,
    #[serde(default)]
    css: Vec<String>,
    #[serde(default)]
    imports: Vec<String>,
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;")
}

fn tag(url: &str) -> String {
    let url = escape(url);
    if url.ends_with(".css") || url.ends_with(".scss") || url.ends_with(".sass") || url.ends_with(".less") {
        format!(r#"<link rel="stylesheet" href="{url}">"#)
    } else {
        format!(r#"<script type="module" src="{url}"></script>"#)
    }
}

pub(crate) fn vite(entries: Value) -> Value {
    let entries: Vec<String> = match entries.as_str() {
        Some(one) => vec![one.to_string()],
        None => entries.try_iter().map(|it| it.map(|v| v.to_string()).collect()).unwrap_or_default(),
    };
    let public = rustvel_core::base_path().join("public");

    if let Ok(hot) = std::fs::read_to_string(public.join("hot")) {
        let hot = hot.trim().trim_end_matches('/');
        let mut tags = vec![tag(&format!("{hot}/@vite/client"))];
        tags.extend(entries.iter().map(|e| tag(&format!("{hot}/{e}"))));
        return Value::from_safe_string(tags.join("\n"));
    }

    let manifest_path =
        ["build/.vite/manifest.json", "build/manifest.json"].iter().map(|p| public.join(p)).find(|p| p.exists());
    let manifest: HashMap<String, Chunk> = manifest_path
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let base = rustvel_core::config::get_or("app.asset_url", String::new());
    let url = |file: &str| format!("{}/build/{file}", base.trim_end_matches('/'));

    let mut tags: Vec<String> = Vec::new();
    let mut add = |t: String| {
        if !tags.contains(&t) {
            tags.push(t);
        }
    };
    if manifest.is_empty() {
        // Not built yet, or the app doesn't use Vite: no tags.
        return Value::from_safe_string(String::new());
    }
    for entry in &entries {
        let Some(chunk) = manifest.get(entry) else {
            tracing::warn!("`{entry}` isn't in the Vite manifest: run `npm run build`");
            continue;
        };
        for import in &chunk.imports {
            for css in manifest.get(import).map(|c| c.css.as_slice()).unwrap_or_default() {
                add(tag(&url(css)));
            }
        }
        for css in &chunk.css {
            add(tag(&url(css)));
        }
        add(tag(&url(&chunk.file)));
    }
    Value::from_safe_string(tags.join("\n"))
}
