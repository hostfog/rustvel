//! A real Chrome against the app: forms with CSRF, validation messages, sessions, a live component.

use rustvel::prelude::*;
use rustvel_browser::Browser;

#[derive(Default, Serialize, Deserialize)]
struct Counter {
    count: i64,
}

impl live::Component for Counter {
    const NAME: &'static str = "counter";
    const VIEW: &'static str = "counter";

    async fn action(&mut self, name: &str, _args: Value) -> Result<()> {
        if name == "add" {
            self.count += 1;
        }
        Ok(())
    }
}

async fn form() -> Result {
    view("form", context! {})
}

async fn save(req: Request) -> Result {
    let data = req.validate_with(&[("name", "required|min:3")]).await?;
    redirect("/done").with("status", format!("Hello, {}!", data["name"].as_str().unwrap_or("")))
}

async fn done() -> Result {
    view("done", context! {})
}

fn web() {
    route::get("/", form);
    route::post("/", save);
    route::get("/done", done);
}

#[tokio::test(flavor = "multi_thread")]
async fn chrome_clicks_through() {
    let base = std::env::temp_dir().join(format!("rustvel-browser-test-{}", std::process::id()));
    std::fs::create_dir_all(base.join("views")).unwrap();
    std::fs::create_dir_all(base.join("public/js")).unwrap();
    std::fs::copy(
        concat!(env!("CARGO_MANIFEST_DIR"), "/../rustvel-cli/templates/starter/public/js/rustvel-live.js"),
        base.join("public/js/rustvel-live.js"),
    )
    .unwrap();
    std::fs::write(
        base.join("views/form.html"),
        r#"<html><head><title>Form</title><script src="/js/rustvel-live.js" defer></script></head><body>
<form method="post" action="/">@csrf<input name="name" value="{{ old('name') }}">@error("name")<p class="error">{{ message }}</p>@enderror<button type="submit">Save</button></form>
{{ live("counter") }}</body></html>"#,
    )
    .unwrap();
    std::fs::write(
        base.join("views/counter.html"),
        r#"<p>Count: <b id="count">{{ count }}</b> <button live:click="add" id="add">Add</button></p>"#,
    )
    .unwrap();
    std::fs::write(base.join("views/done.html"), r#"<html><body><h1>{{ session('status') }}</h1></body></html>"#)
        .unwrap();
    std::env::set_var("RUSTVEL_BASE", &base);
    rustvel::core::config::set(rustvel::core::Config::from_sections([("session", "driver = \"memory\"")]));
    live::register::<Counter>();

    let Ok(browser) = Browser::launch().await else {
        eprintln!("no Chrome here: skipping the browser test");
        return;
    };
    let server = TestServer::start(App::bare().web(web)).await;
    let page = browser.visit(&server.url("/")).await.unwrap();
    assert_eq!(page.title().await.unwrap(), "Form");

    // validation, then success through a real form post with its CSRF token
    page.type_into("input[name=name]", "Al").await.unwrap();
    page.click("button[type=submit]").await.unwrap();
    page.assert_see("The name field must be at least 3 characters.").await;
    assert_eq!(page.value("input[name=name]").await.unwrap(), "Al", "old input comes back");
    page.type_into("input[name=name]", "Param").await.unwrap();
    page.submit("input[name=name]").await.unwrap();
    page.assert_path("/done").await;
    page.assert_see("Hello, Param!").await;

    // a live component
    page.visit(&server.url("/")).await.unwrap();
    page.click("#add").await.unwrap();
    page.click("#add").await.unwrap();
    page.wait_until("document.querySelector('#count').innerText === '2'", "the count to reach 2").await.unwrap();
    page.screenshot(base.join("shot.png")).await.unwrap();
    assert!(std::fs::metadata(base.join("shot.png")).unwrap().len() > 1000);

    browser.close().await;
    let _ = std::fs::remove_dir_all(base);
}
