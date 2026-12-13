//! Social sign-in, the admin panel, the queue dashboard, the inspector and Inertia pages.

use axum::routing::{get, post};
use axum::{Json, Router};
use rustvel::admin::{Field, Filter, Panel, Resource};
use rustvel::prelude::*;
use serde_json::json;

#[derive(Debug, Clone, Model, Serialize, Deserialize)]
struct User {
    id: i64,
    email: String,
}

#[derive(Serialize, Deserialize)]
struct Nudge {
    user: i64,
}

impl Job for Nudge {
    const NAME: &'static str = "nudge";
    async fn handle(self) -> JobResult {
        Err("mail server down".into())
    }
    fn tries() -> u32 {
        1
    }
}

struct Tables;

impl Migration for Tables {
    fn name(&self) -> &'static str {
        "0001_tables"
    }
    fn up(&self, s: &mut Schema) {
        s.create("users", |t| {
            t.id();
            t.string("email", 200);
            t.string("password", 200).nullable();
            t.boolean("admin").default(false);
        });
        s.create("posts", |t| {
            t.id();
            t.foreign_id("user_id");
            t.string("title", 200);
            t.string("status", 20);
            t.string("cover", 255).nullable();
            t.timestamps();
        });
    }
    fn down(&self, _: &mut Schema) {}
}

/// GitHub's three endpoints, enough for the sign-in dance.
async fn fake_github() -> String {
    let app = Router::new()
        .route(
            "/login/oauth/access_token",
            post(|body: String| async move {
                assert!(body.contains("code=good-code") && body.contains("client_secret=shh"), "{body}");
                Json(json!({ "access_token": "gho_token", "token_type": "bearer" }))
            }),
        )
        .route("/user", get(|| async { Json(json!({ "id": 583231, "login": "octocat", "name": "The Octocat", "email": null, "avatar_url": "https://a/o.png" })) }))
        .route(
            "/user/emails",
            get(|| async {
                Json(json!([{ "email": "old@example.com", "primary": false, "verified": true }, { "email": "octo@example.com", "primary": true, "verified": true }]))
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

async fn github_redirect() -> Result {
    social::driver("github")?.redirect()
}

async fn github_callback(req: Request) -> Result {
    let social = social::driver("github")?.user(&req).await?;
    let user = User::first_or_create(json!({ "email": social.email })).await?;
    auth::login(&user);
    text(format!("hello {} ({})", social.nickname.unwrap_or_default(), user.email))
}

async fn page(req: Request) -> Result {
    let name = req.query("name").unwrap_or_default();
    inertia::render("Greeting", json!({ "name": name, "items": [1, 2, 3] }))
}

async fn save(req: Request) -> Result {
    req.validate_with(&[("name", "required")]).await?;
    redirect("/page").with("status", "Saved.")
}

fn web() {
    route::get("/auth/github", github_redirect);
    route::get("/auth/github/callback", github_callback);
    route::get("/page", page);
    route::put("/page", save);
}

#[tokio::test(flavor = "multi_thread")]
async fn social_admin_dashboards_and_inertia() {
    let base = std::env::temp_dir().join(format!("rustvel-packages-{}", std::process::id()));
    std::fs::create_dir_all(base.join("views")).unwrap();
    std::fs::write(base.join("views/app.html"), r#"<div id="app" data-page="{{ page }}"></div>"#).unwrap();
    std::env::set_var("RUSTVEL_BASE", &base);
    let github = fake_github().await;
    rustvel::core::config::set(rustvel::core::Config::from_sections([
        ("session", "driver = \"memory\""),
        ("queue", "driver = \"database\""),
        ("hashing", "rounds = 4"),
        (
            "services",
            format!(
                "[github]\nclient_id = \"cid\"\nclient_secret = \"shh\"\nredirect = \"http://app.test/auth/github/callback\"\n\
                 authorize_url = \"{github}/login/oauth/authorize\"\ntoken_url = \"{github}/login/oauth/access_token\"\n\
                 user_url = \"{github}/user\"\nemails_url = \"{github}/user/emails\""
            )
            .as_str(),
        ),
    ]));
    rustvel::db::connect("sqlite::memory:").await.unwrap();
    rustvel::db::migrate::fresh(&[Box::new(Tables), Box::new(queue::JobsTables)]).await.unwrap();

    let app = || {
        App::bare().web(web).inertia().queue_dashboard().inspector().metrics().admin(
            Panel::new()
                .metric("Posts", || async { Ok(DB::table("posts").count().await?.to_string()) })
                .resource(
                    Resource::new("posts", "Posts")
                        .field(Field::text("title").rules("required|max:200").searchable())
                        .field(
                            Field::select("status", &[("draft", "Draft"), ("live", "Live")])
                                .rules("required|in:draft,live"),
                        )
                        .field(Field::belongs_to("user_id", "users", "email").label("Author").rules("required|integer"))
                        .field(Field::image("cover"))
                        .filter(Filter::select("status", &[("draft", "Draft"), ("live", "Live")]))
                        .action("Publish", |ids| async move {
                            let n = DB::table("posts").where_in("id", ids).update(json!({ "status": "live" })).await?;
                            Ok(format!("{n} published."))
                        })
                        .timestamps(),
                )
                .resource(
                    Resource::new("users", "Users")
                        .field(Field::email("email").rules("required|email"))
                        .field(Field::password("password"))
                        .field(Field::boolean("admin")),
                ),
        )
    };
    let mut browser = TestClient::new(app());

    // social sign-in: a forged state is refused, the real round trip signs in
    let res = browser.get("/auth/github").await.assert_status(302);
    let location = res.location().to_string();
    assert!(location.starts_with(&format!("{github}/login/oauth/authorize?client_id=cid")), "{location}");
    assert!(location.contains("scope=read%3Auser%20user%3Aemail"));
    let state = location.split("state=").nth(1).unwrap().split('&').next().unwrap().to_string();
    browser.get("/auth/github/callback?code=good-code&state=forged").await.assert_status(403);
    browser.get("/auth/github").await;
    let res = browser.get("/auth/github").await;
    let state2 = res.location().split("state=").nth(1).unwrap().split('&').next().unwrap().to_string();
    assert_ne!(state, state2);
    browser
        .get(&format!("/auth/github/callback?code=good-code&state={state2}"))
        .await
        .assert_ok()
        .assert_see("hello octocat (octo@example.com)");
    assert_database_has("users", json!({ "email": "octo@example.com" })).await;

    // admin panel: list, create with validation, edit, search, delete
    browser.get("/admin").await.assert_ok().assert_see("Posts");
    browser.post("/admin/posts", &[("title", ""), ("status", "nope"), ("user_id", "1")]).await.assert_status(302);
    browser.get("/admin/posts/create").await.assert_see("The title field is required.").assert_see("octo@example.com");
    browser
        .post("/admin/posts", &[("title", "First post"), ("status", "live"), ("user_id", "1")])
        .await
        .assert_redirect("/admin/posts");
    browser.post("/admin/posts", &[("title", "Second post"), ("status", "draft"), ("user_id", "1")]).await;
    browser
        .get("/admin/posts")
        .await
        .assert_see("Posts saved.")
        .assert_see("First post")
        .assert_see("Live")
        .assert_see("octo@example.com");
    browser.get("/admin/posts?search=second").await.assert_see("Second post").assert_dont_see("First post");
    browser.get("/admin/posts/1/edit").await.assert_see(r#"value="First post""#);
    browser
        .put("/admin/posts/1", &[("title", "First, edited"), ("status", "live"), ("user_id", "1")])
        .await
        .assert_redirect("/admin/posts");
    assert_database_has("posts", json!({ "id": 1, "title": "First, edited" })).await;
    browser.post("/admin/users", &[("email", "new@example.com"), ("password", "secret123"), ("admin", "1")]).await;
    let hashed: String = DB::table("users")
        .where_("email", "new@example.com")
        .value("password")
        .await
        .unwrap()
        .unwrap()
        .as_str()
        .unwrap()
        .into();
    assert!(hash::check("secret123", &hashed));
    // a ticked checkbox arrives after its hidden "0"
    browser
        .post(
            "/admin/users",
            &[("email", "boss@example.com"), ("password", "secret123"), ("admin", "0"), ("admin", "1")],
        )
        .await;
    assert_database_has("users", json!({ "email": "boss@example.com", "admin": true })).await;
    // filters, actions, bulk delete, CSV, images, metrics
    browser.get("/admin/posts?filter_status=draft").await.assert_see("Second post").assert_dont_see("First, edited");
    browser.post("/admin/posts/bulk", &[("ids", "2"), ("do", "action:0")]).await.assert_redirect("/admin/posts");
    browser.get("/admin/posts").await.assert_see("1 published.");
    assert_database_has("posts", json!({ "id": 2, "status": "live" })).await;
    let csv = browser.get("/admin/posts/export?search=first").await.assert_ok();
    assert!(
        csv.body.starts_with("id,Title,Status,Author,Cover") && csv.body.contains("\"First, edited\""),
        "{}",
        csv.body
    );
    let png = b"\x89PNG\r\n\x1a\n0000IHDR";
    browser
        .upload(
            "/admin/posts",
            &[("title", "With cover"), ("status", "draft"), ("user_id", "1")],
            &[("cover", "c.png", "image/png", png)],
        )
        .await
        .assert_redirect("/admin/posts");
    let cover: String = DB::table("posts")
        .where_("title", "With cover")
        .value("cover")
        .await
        .unwrap()
        .unwrap()
        .as_str()
        .unwrap()
        .into();
    assert!(cover.starts_with("posts/") && cover.ends_with(".png"), "{cover}");
    browser.get("/admin/posts").await.assert_see(&format!(r#"<img class="thumb" src="/storage/{cover}""#));
    browser.get("/admin").await.assert_see("<small>Posts</small><strong>3</strong>");
    browser.post("/admin/posts", &[("title", "Extra"), ("status", "draft"), ("user_id", "1")]).await;
    browser.get("/admin/posts").await.assert_see(r#"name="ids[]" value="4""#);
    browser.post("/admin/posts/bulk", &[("ids[]", "3"), ("ids[]", "4"), ("do", "delete")]).await;
    assert_database_missing("posts", json!({ "id": 3 })).await;
    assert_database_missing("posts", json!({ "id": 4 })).await;

    browser.delete("/admin/posts/2").await.assert_redirect("/admin/posts");
    assert_database_missing("posts", json!({ "id": 2 })).await;
    browser.get("/admin/nothing").await.assert_not_found();

    // queue dashboard
    queue::register::<Nudge>();
    Nudge { user: 1 }.dispatch().await.unwrap();
    queue::work_once("default").await.unwrap();
    let stats = browser.json("GET", "/rustvel/queues/stats", &json!(null)).await.assert_ok().json();
    assert_eq!(stats["failed_total"], 1);
    assert_eq!(stats["failed"][0]["job"], "nudge");
    browser.get("/rustvel/queues").await.assert_ok().assert_see("Queues");
    let id = stats["failed"][0]["id"].as_i64().unwrap();
    browser.json("POST", &format!("/rustvel/queues/failed/{id}/retry"), &json!(null)).await.assert_ok();
    assert_eq!(queue::size("default").await.unwrap(), 1);

    // inspector: the admin requests above, with their queries
    let entries = rustvel::dashboards::entries();
    let edit = entries.iter().find(|e| e["kind"] == "request" && e["path"] == "/admin/posts/1/edit").expect("recorded");
    assert_eq!(edit["status"], 200);
    assert!(entries
        .iter()
        .any(|e| e["kind"] == "query" && e["request"] == edit["id"] && e["sql"].as_str().unwrap().contains("posts")));
    assert!(entries.iter().any(|e| e["kind"] == "job" && e["job"] == "nudge" && e["status"] == "error"));
    assert!(
        !entries.iter().any(|e| e["kind"] == "request" && e["path"].as_str().unwrap().starts_with("/rustvel")),
        "the dashboards hide themselves"
    );

    // the bigger queue dashboard: numbers per job, retry all
    let stats = browser.json("GET", "/rustvel/queues/stats", &json!(null)).await.json();
    assert!(stats["jobs"].as_array().unwrap().iter().any(|j| j["job"] == "nudge" && j["errors"] == 1), "{stats}");
    browser.json("POST", "/rustvel/queues/failed/forget-all", &json!(null)).await.assert_ok();
    assert_database_count("failed_jobs", 0).await;

    // metrics
    let metrics = browser.json("GET", "/rustvel/metrics/stats", &json!(null)).await.assert_ok().json();
    assert!(metrics["requests"].as_u64().unwrap() > 10, "{metrics}");
    assert!(metrics["queries"].as_u64().unwrap() > 10);
    assert_eq!(metrics["per_minute"].as_array().unwrap().len(), 60);
    assert_eq!(metrics["users"][0]["user"], 1, "{metrics}");
    browser.get("/rustvel/metrics").await.assert_ok().assert_see("Metrics");

    // only for the local environment, or who the gate allows
    rustvel::core::config::set(rustvel::core::Config::from_sections([
        ("session", "driver = \"memory\""),
        ("app", "env = \"production\""),
    ]));
    browser.get("/admin").await.assert_status(403);
    browser.get("/rustvel/inspector").await.assert_status(403);
    gate::define("view-admin", |user, _| async move { user == Some(1) });
    browser.get("/admin").await.assert_ok();

    // inertia: HTML on the first visit, JSON after; redirects after PUT become 303; old assets force a reload
    browser
        .get("/page?name=Param")
        .await
        .assert_ok()
        .assert_see("data-page=")
        .assert_see("&quot;component&quot;:&quot;Greeting&quot;");
    let mut spa = TestClient::new(app()).with_header("x-inertia", "true").with_header("x-inertia-version", "");
    let res = spa.get("/page?name=Param").await.assert_ok();
    assert_eq!(res.headers["x-inertia"], "true");
    let page = res.json();
    assert_eq!(
        (page["component"].as_str(), page["props"]["name"].as_str(), page["url"].as_str()),
        (Some("Greeting"), Some("Param"), Some("/page?name=Param"))
    );
    assert_eq!(page["props"]["errors"], json!({}));
    spa.put("/page", &[("name", "")]).await.assert_status(303);
    let page = spa.get("/page").await.json();
    assert_eq!(page["props"]["errors"]["name"], "The name field is required.");
    spa.put("/page", &[("name", "ok")]).await.assert_status(303);
    assert_eq!(spa.get("/page").await.json()["props"]["flash"]["status"], "Saved.");
    let partial = spa
        .request("GET", "/page", &[("x-inertia-partial-component", "Greeting"), ("x-inertia-partial-data", "items")])
        .await
        .json();
    assert!(partial["props"].get("items").is_some() && partial["props"].get("name").is_none());
    let mut stale = TestClient::new(app()).with_header("x-inertia", "true").with_header("x-inertia-version", "old");
    let res = stale.get("/page").await.assert_status(409);
    assert_eq!(res.headers["x-inertia-location"], "/page");

    let _ = std::fs::remove_dir_all(base);
}
