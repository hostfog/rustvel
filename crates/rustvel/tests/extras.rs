//! Policies, `@can` in views, components, translations with plurals, and the testing fakes.

use rustvel::prelude::*;
use serde_json::json;

#[derive(Debug, Clone, Model, Serialize, Deserialize)]
struct User {
    id: i64,
    email: String,
}

#[derive(Debug, Clone, Model, Serialize, Deserialize)]
struct Post {
    id: i64,
    user_id: i64,
    title: String,
}

struct PostPolicy;

impl Policy<Post> for PostPolicy {
    async fn create(&self, user: Option<i64>) -> bool {
        user.is_some()
    }

    async fn update(&self, user: Option<i64>, post: &Post) -> bool {
        user == Some(post.user_id)
    }
}

#[derive(Clone)]
struct PostSaved(i64);

#[derive(Serialize, Deserialize)]
struct Reindex {
    post: i64,
}

impl Job for Reindex {
    const NAME: &'static str = "reindex";
    async fn handle(self) -> JobResult {
        Ok(())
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
        });
        s.create("posts", |t| {
            t.id();
            t.foreign_id("user_id");
            t.string("title", 200);
        });
    }
    fn down(&self, _: &mut Schema) {}
}

async fn show(req: Request) -> Result {
    let post = req.model::<Post>().await?;
    view("posts.show", context! { post, comments => 3 })
}

async fn update(req: Request) -> Result {
    let post = req.model::<Post>().await?;
    gate::authorize("update", &post).await?;
    let data = req.validate_with(&[("title", "required")]).await?;
    Post::query().where_("id", post.id).update(json!({ "title": data["title"] })).await?;
    event::dispatch(PostSaved(post.id)).await;
    Reindex { post: post.id }.dispatch().await?;
    mail::to("editor@example.com").send(&Message::new().subject(format!("Edited: {}", post.title)).text("-")).await?;
    text("saved")
}

async fn create() -> Result {
    gate::authorize_for::<Post>("create").await?;
    text("form")
}

fn web() {
    route::get("/posts/create", create);
    route::get("/posts/{post}", show);
    route::put("/posts/{post}", update);
}

fn boot() {
    gate::policy::<Post, _>(PostPolicy);
}

#[tokio::test(flavor = "multi_thread")]
async fn policies_views_translations_and_fakes() {
    let base = std::env::temp_dir().join(format!("rustvel-extras-{}", std::process::id()));
    for dir in ["views/posts", "views/components", "lang"] {
        std::fs::create_dir_all(base.join(dir)).unwrap();
    }
    std::fs::write(
        base.join("views/components/card.html"),
        r#"<section class="card"><h2>{{ heading }}</h2>{{ slot }}<footer>{{ footer }}</footer></section>"#,
    )
    .unwrap();
    std::fs::write(
        base.join("views/posts/show.html"),
        r#"<x-card :heading="post.title">{{ trans_choice("blog.comments", comments) }}<x-slot:footer>{{ __("Edit") }}</x-slot></x-card>
@can("update-post", post)<a href="/posts/{{ post.id }}/edit">edit</a>@endcan
@auth signed in @endauth @guest guest @endguest"#,
    )
    .unwrap();
    std::fs::write(
        base.join("lang/en.toml"),
        "[blog]\ncomments = \"{0} No comments|{1} One comment|[2,*] :count comments\"\n",
    )
    .unwrap();
    std::fs::write(base.join("lang/es.json"), r#"{"Edit": "Editar"}"#).unwrap();
    std::env::set_var("RUSTVEL_BASE", &base);

    rustvel::core::config::set(rustvel::core::Config::from_sections([
        ("session", "driver = \"memory\""),
        ("queue", "driver = \"database\""),
    ]));
    rustvel::db::connect("sqlite::memory:").await.unwrap();
    rustvel::db::migrate::fresh(&[Box::new(Tables)]).await.unwrap();
    let ann = User::create(json!({"email": "ann@example.com"})).await.unwrap();
    let bob = User::create(json!({"email": "bob@example.com"})).await.unwrap();
    Post::create(json!({"user_id": ann.id, "title": "Hello"})).await.unwrap();

    // guests
    let mut guest = TestClient::new(App::bare().web(web).boot(boot));
    guest
        .get("/posts/1")
        .await
        .assert_ok()
        .assert_see(r#"<section class="card"><h2>Hello</h2>3 comments<footer>Edit</footer></section>"#)
        .assert_dont_see("/edit")
        .assert_see("guest")
        .assert_dont_see("signed in");
    guest.get("/posts/create").await.assert_status(403);

    // the owner
    mail::fake();
    queue::fake();
    event::fake();
    let mut owner = TestClient::new(App::bare().web(web).boot(boot)).acting_as(&ann);
    owner.get("/posts/1").await.assert_see("/posts/1/edit").assert_see("signed in");
    owner.get("/posts/create").await.assert_ok();
    owner.put("/posts/1", &[("title", "Hello again")]).await.assert_ok();
    assert_database_has("posts", json!({ "id": 1, "title": "Hello again" })).await;
    assert_database_missing("posts", json!({ "title": "Hello" })).await;
    assert_database_count("users", 2).await;
    mail::assert_sent_to("editor@example.com");
    mail::assert_sent(|m| m.subject == "Edited: Hello");
    queue::assert_pushed::<Reindex>();
    assert_eq!(queue::pushed::<Reindex>()[0].post, 1);
    event::assert_dispatched::<PostSaved>();
    assert_eq!(event::dispatched::<PostSaved>()[0].0, 1);

    // someone else
    let mut other = TestClient::new(App::bare().web(web).boot(boot)).acting_as(&bob);
    other.put("/posts/1", &[("title", "Mine now")]).await.assert_status(403);
    other.get("/posts/1").await.assert_dont_see("/edit");

    // translations
    assert_eq!(trans_choice("blog.comments", 0, &[]), "No comments");
    assert_eq!(trans_choice("blog.comments", 1, &[]), "One comment");
    rustvel::core::config::set(rustvel::core::Config::from_sections([(
        "app",
        "locale = \"es\"\nfallback_locale = \"en\"",
    )]));
    assert_eq!(__("Edit", &[]), "Editar");
    assert_eq!(trans_choice("blog.comments", 5, &[]), "5 comments", "falls back to English");

    let _ = std::fs::remove_dir_all(base);
}
