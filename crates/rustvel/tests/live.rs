//! Live components: the first render, actions, bound fields, and tampered state.

use rustvel::prelude::*;
use serde_json::json;

#[derive(Default, Serialize, Deserialize)]
struct Todos {
    items: Vec<String>,
    draft: String,
    #[serde(default)]
    admin: bool,
}

impl live::Component for Todos {
    const NAME: &'static str = "todos";
    const VIEW: &'static str = "live/todos";

    async fn action(&mut self, name: &str, args: Value) -> Result<()> {
        match name {
            "add" if !self.draft.trim().is_empty() => {
                self.items.push(std::mem::take(&mut self.draft));
            }
            "remove" => {
                let i = args.as_u64().unwrap_or(0) as usize;
                if i < self.items.len() {
                    self.items.remove(i);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn bindable() -> &'static [&'static str] {
        &["draft"]
    }
}

fn web() {
    route::get("/", || async { view("home", context! {}) });
}

fn attr(html: &str, name: &str) -> String {
    let start = html.find(&format!("{name}=\"")).unwrap() + name.len() + 2;
    let end = html[start..].find('"').unwrap() + start;
    html[start..end].replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

#[tokio::test(flavor = "multi_thread")]
async fn todos() {
    let base = std::env::temp_dir().join(format!("rustvel-live-{}", std::process::id()));
    std::fs::create_dir_all(base.join("views/live")).unwrap();
    std::fs::write(base.join("views/home.html"), r#"<h1>Todo</h1>{{ live("todos", {"items": ["milk"]}) }}"#).unwrap();
    std::fs::write(
        base.join("views/live/todos.html"),
        r#"<ul>{% for item in items %}<li>{{ item }} <button live:click="remove({{ loop.index0 }})">x</button></li>{% endfor %}</ul>
<form live:submit="add"><input live:model="draft" value="{{ draft }}"></form>{% if admin %}ADMIN{% endif %}"#,
    )
    .unwrap();
    std::env::set_var("RUSTVEL_BASE", &base);
    rustvel::core::config::set(rustvel::core::Config::from_sections([("session", "driver = \"memory\"")]));
    live::register::<Todos>();

    let mut app = TestClient::new(App::bare().web(web));
    let page = app.get("/").await.assert_ok().assert_see("<li>milk ").body.clone();
    let (state, signature) = (attr(&page, "data-state"), attr(&page, "data-signature"));

    let call = |state: &str, signature: &str, updates: Value, action: &str, args: Value| json!({ "component": "todos", "state": state, "signature": signature, "updates": updates, "action": action, "args": args });
    let res = app
        .json("POST", "/live", &call(&state, &signature, json!({ "draft": "bread" }), "add", json!([])))
        .await
        .assert_ok();
    let reply = res.json();
    let html = reply["html"].as_str().unwrap();
    assert!(html.contains("<li>milk ") && html.contains("<li>bread "), "{html}");
    let (state, signature) =
        (reply["state"].as_str().unwrap().to_string(), reply["signature"].as_str().unwrap().to_string());

    let reply = app.json("POST", "/live", &call(&state, &signature, json!({}), "remove", json!(0))).await.json();
    assert!(!reply["html"].as_str().unwrap().contains("milk"));

    // Only bindable fields can be set from the browser, and the state can't be edited.
    let reply =
        app.json("POST", "/live", &call(&state, &signature, json!({ "admin": true }), "", json!([]))).await.json();
    assert!(!reply["html"].as_str().unwrap().contains("ADMIN"));
    let forged = state.replace("\"admin\":false", "\"admin\":true");
    app.json("POST", "/live", &call(&forged, &signature, json!({}), "", json!([]))).await.assert_status(403);

    let _ = std::fs::remove_dir_all(base);
}
