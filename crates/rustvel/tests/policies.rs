//! Gates, route model binding, "remember me", database rules and API resources together.

use rustvel::prelude::*;
use serde_json::json;

#[derive(Debug, Clone, Model, Serialize, Deserialize)]
#[model(hidden = "password, remember_token")]
struct User {
    id: i64,
    email: String,
    password: String,
    remember_token: Option<String>,
}

#[derive(Debug, Clone, Model, Serialize, Deserialize)]
struct Post {
    id: i64,
    user_id: i64,
    title: String,
    created_at: Option<DateTime>,
    updated_at: Option<DateTime>,
}

struct PostResource;

impl Resource for PostResource {
    type Item = Post;
    fn to_json(post: &Post) -> Value {
        json!({ "id": post.id, "title": post.title, "posted": post.created_at.map(|d| d.date()) })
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
            t.string("email", 200).unique();
            t.string("password", 200);
            t.remember_token();
        });
        s.create("posts", |t| {
            t.id();
            t.foreign_id("user_id");
            t.string("title", 200);
            t.timestamps();
        });
    }
    fn down(&self, _: &mut Schema) {}
}

async fn login(req: Request) -> Result {
    let data = req.validate_with(&[("email", "required|email|exists:users,email"), ("password", "required")]).await?;
    let user = auth::attempt::<User>(data["email"].as_str().unwrap(), data["password"].as_str().unwrap()).await?;
    let user = user.ok_or_else(|| Error::invalid("email", "Wrong password."))?;
    if req.has("remember") {
        auth::remember(&user).await?;
    }
    text("signed in")
}

async fn register(req: Request) -> Result {
    req.validate_with(&[("email", "required|email|unique:users,email")]).await?;
    text("ok")
}

async fn show(req: Request) -> Result {
    PostResource::make(&req.model::<Post>().await?)
}

async fn update(req: Request) -> Result {
    let post = req.model::<Post>().await?;
    gate::authorize("update-post", &post).await?;
    text(format!("updated {}", post.id))
}

async fn index(req: Request) -> Result {
    let page = req.query("page").and_then(|p| p.parse().ok()).unwrap_or(1);
    PostResource::paginated(&Post::query().oldest("id").paginate(2, page).await?)
}

async fn me() -> Result {
    let user: User = auth::user().await?.ok_or_else(|| abort(401))?;
    json(user.public())
}

fn web() {
    route::post("/login", login);
    route::post("/register", register);
    route::get("/me", me);
    route::get("/posts", index);
    route::get("/posts/{post}", show);
    route::put("/posts/{post}", update);
    route::get("/reports", || async { "reports" }).middleware(can("see-reports"));
}

fn boot() {
    gate::define("update-post", |user, post| async move { post["user_id"].as_i64() == user });
    gate::define("see-reports", |user, _| async move { user == Some(1) });
}

#[tokio::test]
async fn everyday_features() {
    rustvel::core::config::set(rustvel::core::Config::from_sections([
        ("session", "driver = \"memory\""),
        ("hashing", "rounds = 4"),
    ]));
    rustvel::db::connect("sqlite::memory:").await.unwrap();
    rustvel::db::migrate::fresh(&[Box::new(Tables)]).await.unwrap();
    let password = hash::make("secret").unwrap();
    let ann = User::create(json!({"email": "ann@example.com", "password": password})).await.unwrap();
    let bob = User::create(json!({"email": "bob@example.com", "password": password})).await.unwrap();
    for (owner, title) in [(ann.id, "Ann's"), (bob.id, "Bob's"), (ann.id, "Ann's second")] {
        Post::create(json!({"user_id": owner, "title": title})).await.unwrap();
    }

    let mut app = TestClient::new(App::bare().web(web).boot(boot));

    // database rules
    app.json("POST", "/register", &json!({"email": "ann@example.com"}))
        .await
        .assert_invalid(&["email"])
        .assert_see("The email has already been taken.");
    app.json("POST", "/register", &json!({"email": "new@example.com"})).await.assert_ok();
    app.json("POST", "/login", &json!({"email": "zed@example.com", "password": "x"}))
        .await
        .assert_see("The selected email is invalid.");

    // route model binding and resources
    app.get("/posts/2").await.assert_ok().assert_json("data.title", json!("Bob's"));
    app.get("/posts/99").await.assert_not_found();
    app.get("/posts?page=2")
        .await
        .assert_json("data.0.title", json!("Ann's second"))
        .assert_json("meta.last_page", json!(2));
    assert_eq!(
        app.get("/posts/1").await.json()["data"]["posted"].as_str().unwrap().len(),
        10,
        "DateTime field read from the row"
    );

    // gates
    app.put("/posts/1", &[]).await.assert_status(403);
    app.post("/login", &[("email", "ann@example.com"), ("password", "secret"), ("remember", "on")]).await.assert_ok();
    app.put("/posts/1", &[]).await.assert_ok().assert_see("updated 1");
    app.put("/posts/2", &[]).await.assert_status(403);
    app.get("/reports").await.assert_ok();
    app.get("/me")
        .await
        .assert_ok()
        .assert_dont_see("password")
        .assert_dont_see("remember_token")
        .assert_see("ann@example.com");

    // "remember me": a browser with only the cookie (the session gone) is signed back in
    let remember = app.cookie("remember_token").expect("a remember cookie");
    let mut later =
        TestClient::new(App::bare().web(web).boot(boot)).with_header("cookie", &format!("remember_token={remember}"));
    later.get("/me").await.assert_ok().assert_see("ann@example.com");
    let mut forged = TestClient::new(App::bare().web(web).boot(boot)).with_header("cookie", "remember_token=forged");
    forged.get("/me").await.assert_status(401);
}
