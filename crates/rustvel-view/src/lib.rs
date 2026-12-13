//! Views: Jinja templates in `views/`, rendered with auto-escaping.
//!
//! `views/posts/index.html`:
//!
//! ```jinja
//! {% extends "layouts/app.html" %}
//! {% block content %}
//!   {% if session("status") %}<p class="status">{{ session("status") }}</p>{% endif %}
//!   <form method="post" action="{{ route('posts.store') }}">
//!     {{ csrf_field() }}
//!     <input name="title" value="{{ old('title') }}">
//!     {% if error("title") %}<p class="error">{{ error("title") }}</p>{% endif %}
//!   </form>
//!   {% for post in posts %}<a href="{{ route('posts.show', post.id) }}">{{ post.title }}</a>{% endfor %}
//! {% endblock %}
//! ```
//!
//! ```ignore
//! view("posts.index", context! { posts })
//! ```
//!
//! Template shorthand works too: components (`<x-alert>`), slots, stacks, `@csrf`, `@can`, `@vite` and more.
//! See the `shorthand` and `components` modules.

pub mod components;
pub mod shorthand;
mod vite;

use std::sync::{Arc, OnceLock, RwLock};

use minijinja::value::{Rest, Value};
use minijinja::{Environment, Error};
use rustvel_http::response::html;
use rustvel_http::session;
use serde::Serialize;

pub use minijinja::context;
pub use minijinja::Value as ViewValue;

type Function = Box<dyn Fn(&mut Environment<'static>) + Send + Sync>;

/// Swapped whole, never edited in place: a render takes its own `Arc` and lets go of the lock before running the
/// template, so a nested render (live components) never waits on a writer queued behind the outer one.
static ENV: OnceLock<RwLock<Arc<Environment<'static>>>> = OnceLock::new();
static EXTRAS: RwLock<Vec<Function>> = RwLock::new(Vec::new());

fn env() -> &'static RwLock<Arc<Environment<'static>>> {
    ENV.get_or_init(|| RwLock::new(Arc::new(build())))
}

fn build() -> Environment<'static> {
    let mut env = Environment::new();
    let files = minijinja::path_loader(rustvel_core::base_path().join("views"));
    env.set_loader(move |name| Ok(files(name)?.map(|source| shorthand::compile(&source))));
    env.set_auto_escape_callback(|name| {
        if name.ends_with(".txt") {
            minijinja::AutoEscape::None
        } else {
            minijinja::AutoEscape::Html
        }
    });
    env.set_undefined_behavior(minijinja::UndefinedBehavior::Lenient);

    env.add_function("csrf_token", session::csrf_token);
    env.add_function("csrf_field", || {
        Value::from_safe_string(format!(r#"<input type="hidden" name="_token" value="{}">"#, session::csrf_token()))
    });
    env.add_function("method_field", |method: String| {
        let method: String = method.chars().filter(char::is_ascii_alphabetic).collect();
        Value::from_safe_string(format!(r#"<input type="hidden" name="_method" value="{}">"#, method.to_uppercase()))
    });
    env.add_function("old", |field: String, default: Option<String>| {
        session::old(&field).or(default).unwrap_or_default()
    });
    env.add_function("error", |field: String| session::errors().first(&field).map(str::to_string));
    env.add_function("errors", || Value::from_serialize(session::errors()));
    env.add_function("session", |key: String| {
        let value: Option<serde_json::Value> = session::session().get(&key);
        value.map(Value::from_serialize).unwrap_or(Value::UNDEFINED)
    });
    env.add_function("route", |name: String, params: Rest<Value>| {
        let values: Vec<String> = params.iter().map(|v| v.to_string()).collect();
        rustvel_routing::url::route(&name, values.as_slice())
    });
    env.add_function("url", |path: String| {
        let base: String = rustvel_core::config::get_or("app.url", String::new());
        format!("{}/{}", base.trim_end_matches('/'), path.trim_start_matches('/'))
    });
    env.add_function("asset", |path: String| {
        let base: String = rustvel_core::config::get_or("app.asset_url", String::new());
        format!("{}/{}", base.trim_end_matches('/'), path.trim_start_matches('/'))
    });
    env.add_function("component", components::component);
    env.add_function("stack", components::stack);
    env.add_filter("push", components::push);
    env.add_filter("slot", components::slot);
    env.add_function("vite", vite::vite);
    env.add_function("config", |key: String| {
        let value: Option<serde_json::Value> = rustvel_core::config::get(&key);
        value.map(Value::from_serialize).unwrap_or(Value::UNDEFINED)
    });
    for extra in EXTRAS.read().unwrap_or_else(|e| e.into_inner()).iter() {
        extra(&mut env);
    }
    env
}

/// Adds a function every template can call: `view::function("money", |args| ...)`. Call it at boot.
pub fn function(name: &'static str, f: impl Fn(&[Value]) -> Value + Send + Sync + 'static) {
    let f = std::sync::Arc::new(f);
    EXTRAS.write().unwrap_or_else(|e| e.into_inner()).push(Box::new(move |env| {
        let f = f.clone();
        env.add_function(name, move |args: Rest<Value>| f(&args));
    }));
    rebuild();
}

fn rebuild() {
    if let Some(lock) = ENV.get() {
        *lock.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(build());
    }
}

/// Shares a value with every template.
pub fn share(name: &'static str, value: impl Serialize) {
    let value = Value::from_serialize(value);
    EXTRAS.write().unwrap_or_else(|e| e.into_inner()).push(Box::new(move |env| env.add_global(name, value.clone())));
    rebuild();
}

/// `posts.index` → `posts/index.html`.
fn file_name(name: &str) -> String {
    if name.ends_with(".html") || name.ends_with(".txt") {
        name.to_string()
    } else {
        format!("{}.html", name.replace('.', "/"))
    }
}

/// Renders a view to text, for mail bodies and the like.
pub fn render(name: &str, context: impl Serialize) -> Result<String, Error> {
    thread_local! {
        // Views rendered from inside a view (live components) keep the outer render's templates and stacks.
        static DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    }
    let nested = DEPTH.with(|d| d.get()) > 0;
    if rustvel_core::debug() && !nested {
        // Pick up edits without a restart while developing.
        let mut lock = env().write().unwrap_or_else(|e| e.into_inner());
        let mut fresh = Environment::clone(&lock);
        fresh.clear_templates();
        *lock = Arc::new(fresh);
    }
    let env = Arc::clone(&env().read().unwrap_or_else(|e| e.into_inner()));
    let template = env.get_template(&file_name(name))?;
    DEPTH.with(|d| d.set(d.get() + 1));
    let result = if nested { template.render(context) } else { components::with_stacks(|| template.render(context)) };
    DEPTH.with(|d| d.set(d.get() - 1));
    result
}

/// Whether `views/<name>.html` exists: `exists("oauth.authorize")`.
pub fn exists(name: &str) -> bool {
    rustvel_core::base_path().join("views").join(file_name(name)).is_file()
}

/// Renders a view as the response.
pub fn view(name: &str, context: impl Serialize) -> rustvel_http::Result {
    match render(name, context) {
        Ok(page) => html(page),
        Err(err) => {
            let detail = if rustvel_core::debug() { format!("{err:#}") } else { err.to_string() };
            Err(rustvel_http::Error::Internal(format!("view {name}: {detail}").into()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_with_layouts_and_escaping() {
        let dir = std::env::temp_dir().join(format!("rustvel-views-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("views/layouts")).unwrap();
        std::fs::create_dir_all(dir.join("views/posts")).unwrap();
        std::fs::write(dir.join("views/layouts/app.html"), "<main>{% block content %}{% endblock %}</main>").unwrap();
        std::fs::write(
            dir.join("views/posts/show.html"),
            "{% extends \"layouts/app.html\" %}{% block content %}<h1>{{ title }}</h1>{{ method_field('put') }}{% endblock %}",
        )
        .unwrap();
        std::env::set_var("RUSTVEL_BASE", &dir);

        let out = render("posts.show", context! { title => "<script>" }).unwrap();
        assert_eq!(out, r#"<main><h1>&lt;script&gt;</h1><input type="hidden" name="_method" value="PUT"></main>"#);
        assert!(render("posts.missing", context! {}).is_err());

        std::fs::create_dir_all(dir.join("views/components")).unwrap();
        std::fs::create_dir_all(dir.join("public/build/.vite")).unwrap();
        std::fs::write(
            dir.join("views/components/alert.html"),
            "<div class=\"alert-{{ type }}\" {{ attributes }}>{% if title %}<b>{{ title }}</b>{% endif %}{{ slot }}</div>",
        )
        .unwrap();
        std::fs::write(
            dir.join("views/layouts/page.html"),
            "<head>@stack(\"css\")</head>{% block body %}{% endblock %}",
        )
        .unwrap();
        std::fs::write(
            dir.join("views/page.html"),
            "{% extends \"layouts/page.html\" %}{% block body %}@push(\"css\")<style></style>@endpush\
             <x-alert type=\"error\" :count=\"n\"><x-slot:title>Oops</x-slot> {{ msg }} </x-alert>@vite(\"app.js\"){% endblock %}",
        )
        .unwrap();
        std::fs::write(
            dir.join("public/build/.vite/manifest.json"),
            r#"{"app.js": {"file": "assets/app-1a2b.js", "css": ["assets/app-3c4d.css"]}}"#,
        )
        .unwrap();
        let out = render("page", context! { msg => "<hi>", n => 3 }).unwrap();
        assert_eq!(
            out,
            "<head><style></style></head><div class=\"alert-error\" type=\"error\"><b>Oops</b>&lt;hi&gt;</div>\
             <link rel=\"stylesheet\" href=\"/build/assets/app-3c4d.css\">\n<script type=\"module\" src=\"/build/assets/app-1a2b.js\"></script>"
        );
        std::fs::write(dir.join("public/hot"), "http://localhost:5173").unwrap();
        assert!(render("page", context! {}).unwrap().contains("http://localhost:5173/@vite/client"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn names_to_files() {
        assert_eq!(file_name("posts.index"), "posts/index.html");
        assert_eq!(file_name("emails/welcome.txt"), "emails/welcome.txt");
    }
}
