//! A small app using most of the framework at once, driven by `TestClient`.

use rustvel::prelude::*;
use serde_json::json;

#[derive(Debug, Clone, Model, Serialize, Deserialize)]
struct User {
    id: i64,
    name: String,
    email: String,
    password: String,
    created_at: Option<String>,
    updated_at: Option<String>,
}

#[derive(Deserialize, Validate)]
struct Register {
    #[validate("required|max:50")]
    name: String,
    #[validate("required|email")]
    email: String,
    #[validate("required|min:8|confirmed")]
    password: String,
}

#[derive(Clone)]
struct Registered(String);

struct Welcome(String);

impl Mailable for Welcome {
    fn build(&self) -> Message {
        Message::new().subject(format!("Welcome, {}", self.0)).text("Thanks for joining.")
    }
}

#[derive(Serialize, Deserialize)]
struct SendWelcome {
    email: String,
    name: String,
}

impl Job for SendWelcome {
    const NAME: &'static str = "send_welcome";
    async fn handle(self) -> JobResult {
        mail::to(self.email).send(&Welcome(self.name)).await
    }
}

struct Users;

impl Migration for Users {
    fn name(&self) -> &'static str {
        "2026_01_01_000000_create_users_table"
    }
    fn up(&self, s: &mut Schema) {
        s.create("users", |t| {
            t.id();
            t.string("name", 50);
            t.string("email", 255).unique();
            t.string("password", 255);
            t.timestamps();
        });
    }
    fn down(&self, s: &mut Schema) {
        s.drop_if_exists("users");
    }
}

async fn register(req: Request) -> Result {
    let input: Register = req.validate().await?;
    if User::query().where_("email", &input.email).exists().await? {
        return Err(Error::invalid("email", "The email has already been taken."));
    }
    let user = User::create(json!({
        "name": input.name,
        "email": input.email,
        "password": hash::make(&input.password)?,
    }))
    .await?;
    auth::login(&user);
    event::dispatch(Registered(user.email.clone())).await;
    redirect(route("home", ())).with("status", "Welcome aboard!")
}

async fn login(req: Request) -> Result {
    let data = req.validate_with(&[("email", "required|email"), ("password", "required")]).await?;
    let (email, password) = (data["email"].as_str().unwrap_or(""), data["password"].as_str().unwrap_or(""));
    match auth::attempt::<User>(email, password).await? {
        Some(_) => auth::redirect_intended("/"),
        None => Err(Error::invalid("email", __("auth.failed", &[]))),
    }
}

async fn logout() -> Result {
    auth::logout();
    redirect("/")
}

async fn home() -> Result {
    let user: Option<User> = auth::user().await?;
    view("home", context! { user, posts => ["First", "Second"] })
}

async fn dashboard() -> Result {
    let user: User = auth::user().await?.ok_or_else(|| abort(401))?;
    text(format!("Dashboard for {}", user.name))
}

async fn me() -> Result {
    json(auth::user::<User>().await?)
}

async fn token(req: Request) -> Result {
    let data = req.validate_with(&[("email", "required|email"), ("password", "required")]).await?;
    let user = User::query().where_("email", &data["email"]).first_or_fail().await?;
    if !auth::validate(&user, data["password"].as_str().unwrap_or("")) {
        abort!(401, "Wrong email or password.");
    }
    json(json!({ "token": auth::create_token(user.id, "test").await? }))
}

async fn show_user(req: Request) -> Result {
    let id: i64 = req.param("user").and_then(|v| v.parse().ok()).unwrap_or(0);
    json(User::find_or_fail(id).await?)
}

async fn ping() -> Result {
    text("pong")
}

fn web() {
    route::get("/", home).name("home");
    route::get("/login", || async { text("login page") }).name("login").middleware(auth::guest_only);
    route::post("/login", login).middleware(throttle(3, 1));
    route::post("/register", register);
    route::post("/logout", logout);
    route::middleware(auth::authenticate).group(|| {
        route::get("/dashboard", dashboard).name("dashboard");
    });
}

fn api() {
    route::post("/token", token);
    route::get("/users/{user}", show_user);
    route::middleware(auth::token).group(|| {
        route::get("/me", me);
    });
    route::get("/ping", ping).middleware(throttle(2, 1));
}

fn boot() {
    queue::register::<SendWelcome>();
    event::listen(|e: Registered| async move { SendWelcome { email: e.0, name: "friend".into() }.dispatch().await });
}

/// Both tests share the process, so whichever runs first sets the config.
fn config() {
    rustvel::core::config::set(rustvel::core::Config::from_sections([
        ("session", "driver = \"memory\""),
        ("mail", "mailer = \"array\""),
        ("hashing", "rounds = 4"),
    ]));
}

async fn app() -> App {
    let base = std::env::temp_dir().join(format!("rustvel-full-{}", std::process::id()));
    std::fs::create_dir_all(base.join("views/layouts")).unwrap();
    std::fs::create_dir_all(base.join("lang")).unwrap();
    std::fs::create_dir_all(base.join("public")).unwrap();
    std::fs::write(base.join("views/layouts/app.html"), "<body>{% block content %}{% endblock %}</body>").unwrap();
    std::fs::write(
        base.join("views/home.html"),
        r#"{% extends "layouts/app.html" %}{% block content %}{% if session("status") %}<p>{{ session("status") }}</p>{% endif %}{% if user %}Hi {{ user.name }}{% else %}Guest{% endif %}{% for p in posts %}<li>{{ p }}</li>{% endfor %}{{ __("site.title") }}{% endblock %}"#,
    )
    .unwrap();
    std::fs::write(
        base.join("lang/en.toml"),
        "[site]\ntitle = \"Rustvel Test\"\n[auth]\nfailed = \"These credentials do not match our records.\"\n",
    )
    .unwrap();
    std::fs::write(base.join("public/robots.txt"), "User-agent: *").unwrap();
    std::env::set_var("RUSTVEL_BASE", &base);

    config();
    rustvel::db::connect("sqlite::memory:").await.unwrap();
    rustvel::db::migrate::fresh(&[Box::new(Users), Box::new(auth::AuthTables)]).await.unwrap();
    App::bare().web(web).api(api).boot(boot)
}

#[tokio::test]
async fn the_whole_app() {
    let mut app = TestClient::new(app().await);

    app.get("/").await.assert_ok().assert_see("Guest").assert_see("<li>Second</li>").assert_see("Rustvel Test");
    app.get("/robots.txt").await.assert_ok().assert_see("User-agent");
    app.get("/nope").await.assert_not_found();

    // guests are sent to sign in, then back
    app.get("/dashboard").await.assert_redirect("/login");

    // validation goes back with errors
    app.post(
        "/register",
        &[("name", "Param"), ("email", "nope"), ("password", "short"), ("password_confirmation", "x")],
    )
    .await
    .assert_redirect("/");

    // registering signs in, fires the event, which queues (sync) a welcome mail
    mail::clear_sent();
    let form = [
        ("name", "Param"),
        ("email", "param@example.com"),
        ("password", "secret123"),
        ("password_confirmation", "secret123"),
    ];
    app.post("/register", &form).await.assert_redirect("/");
    assert_eq!(mail::sent().len(), 1);
    assert_eq!(mail::sent()[0].to, ["param@example.com"]);
    app.get("/").await.assert_see("<p>Welcome aboard!</p>").assert_see("Hi Param");
    app.get("/").await.assert_dont_see("Welcome aboard!");
    app.post("/register", &form).await;
    assert_eq!(User::query().count().await.unwrap(), 1, "the email is taken");

    app.get("/login").await.assert_redirect("/");
    app.get("/dashboard").await.assert_ok().assert_see("Dashboard for Param");
    app.post("/logout", &[]).await.assert_redirect("/");
    app.get("/dashboard").await.assert_redirect("/login");

    // sign in sends you where you were going
    app.post("/login", &[("email", "param@example.com"), ("password", "wrong")]).await.assert_redirect("/");
    app.post("/login", &[("email", "param@example.com"), ("password", "secret123")])
        .await
        .assert_redirect("/dashboard");
    app.post("/logout", &[]).await;
    app.post("/login", &[("email", "param@example.com"), ("password", "wrong")]).await.assert_redirect("/");
    app.post("/login", &[("email", "param@example.com"), ("password", "x")]).await.assert_status(429);

    // API: tokens, JSON errors, 404s from find_or_fail, rate limits
    let mut api = TestClient::new(App::bare().web(web).api(api));
    api.json("GET", "/api/me", &json!({})).await.assert_status(401);
    api.json("POST", "/api/token", &json!({"email": "bad"})).await.assert_invalid(&["email", "password"]);
    let res = api
        .json("POST", "/api/token", &json!({"email": "param@example.com", "password": "secret123"}))
        .await
        .assert_ok();
    let token = res.json()["token"].as_str().unwrap().to_string();
    let mut api = api.with_header("authorization", &format!("Bearer {token}"));
    api.json("GET", "/api/me", &json!({})).await.assert_ok().assert_json("email", json!("param@example.com"));
    api.json("GET", "/api/users/999", &json!({})).await.assert_not_found().assert_json("message", json!("Not Found"));
    api.get("/api/ping").await.assert_ok();
    api.get("/api/ping").await.assert_ok();
    api.get("/api/ping").await.assert_status(429);
}

#[tokio::test]
async fn scheduler_and_cache() {
    config();
    schedule::call("count", || async {
        cache::increment("ticks", 1).await;
        Ok::<(), String>(())
    })
    .every_five_minutes();
    let at = rustvel::core::time::DateTime::parse("2026-11-30 10:05:00").unwrap();
    for task in schedule::due(&at) {
        if let schedule::Action::Call(run) = task.action {
            run().await.unwrap();
        }
    }
    assert_eq!(cache::get::<i64>("ticks").await, Some(1));
    assert!(schedule::due(&rustvel::core::time::DateTime::parse("2026-11-30 10:06:00").unwrap()).is_empty());
}
