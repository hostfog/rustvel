//! Runs against an in-memory SQLite database, or the database in `RUSTVEL_TEST_DATABASE_URL`
//! (for example `postgres://postgres@127.0.0.1/rustvel_test`).

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::migrate::{self, Migration};
use crate::{factory, table, transaction, EagerLoad, Error, Events, Factory, Model, Schema};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct User {
    id: i64,
    name: String,
    admin: bool,
    created_at: Option<String>,
    updated_at: Option<String>,
}

impl Events for User {}

impl Model for User {
    const TABLE: &'static str = "users";
    const HIDDEN: &'static [&'static str] = &["admin", "updated_at"];
    const TIMESTAMPS: bool = true;
    fn key(&self) -> i64 {
        self.id
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Post {
    id: i64,
    user_id: i64,
    title: String,
    votes: i64,
    tags: Option<Vec<String>>,
}

impl Events for Post {}

impl Model for Post {
    const TABLE: &'static str = "posts";
    fn key(&self) -> i64 {
        self.id
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Tag {
    id: i64,
    name: String,
}

static TAGS_DELETED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl Events for Tag {
    fn creating(attributes: &mut serde_json::Map<String, serde_json::Value>) {
        let name = attributes["name"].as_str().unwrap_or_default().trim().to_lowercase();
        attributes.insert("name".into(), name.into());
    }

    async fn deleted(&self) -> crate::Result<()> {
        TAGS_DELETED.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
}

impl Model for Tag {
    const TABLE: &'static str = "tags";
    fn key(&self) -> i64 {
        self.id
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Note {
    id: i64,
    body: String,
    deleted_at: Option<String>,
}

impl Events for Note {}

impl Model for Note {
    const TABLE: &'static str = "notes";
    const SOFT_DELETES: bool = true;
    fn key(&self) -> i64 {
        self.id
    }
}

impl Factory for User {
    fn definition() -> serde_json::Value {
        json!({ "name": rustvel_core::fake::name(), "admin": false })
    }
}

struct CreateTables;

impl Migration for CreateTables {
    fn name(&self) -> &'static str {
        "2026_01_01_000001_create_tables"
    }
    fn up(&self, s: &mut Schema) {
        s.create("users", |t| {
            t.id();
            t.string("name", 100);
            t.boolean("admin").default(false);
            t.timestamps();
        });
        s.create("posts", |t| {
            t.id();
            t.foreign_id("user_id").constrained("users").cascade_on_delete();
            t.string("title", 200);
            t.integer("votes").default(0);
            t.json("tags").nullable();
        });
        s.create("tags", |t| {
            t.id();
            t.string("name", 50).unique();
        });
        s.create("settings", |t| {
            t.id();
            t.string("key", 50).unique();
            t.string("value", 200);
            t.json("meta").nullable();
        });
        s.create("comments", |t| {
            t.id();
            t.morphs("commentable");
            t.string("body", 200);
        });
        s.create("notes", |t| {
            t.id();
            t.text("body");
            t.soft_deletes();
        });
        s.create("post_tag", |t| {
            t.foreign_id("post_id").constrained("posts").cascade_on_delete();
            t.foreign_id("tag_id").constrained("tags").cascade_on_delete();
            t.primary(&["post_id", "tag_id"]);
        });
    }
    fn down(&self, s: &mut Schema) {
        for t in ["post_tag", "comments", "settings", "notes", "tags", "posts", "users"] {
            s.drop_if_exists(t);
        }
    }
}

struct AddBio;

impl Migration for AddBio {
    fn name(&self) -> &'static str {
        "2026_01_02_000001_add_bio_to_users"
    }
    fn up(&self, s: &mut Schema) {
        s.table("users", |t| {
            t.text("bio").nullable();
        });
    }
    fn down(&self, s: &mut Schema) {
        s.table("users", |t| t.drop_column("bio"));
    }
}

fn migrations() -> Vec<Box<dyn Migration>> {
    vec![Box::new(AddBio), Box::new(CreateTables)]
}

/// One database for the whole file: tests run one at a time on it, in a fixed order.
#[tokio::test]
async fn database() {
    let url = std::env::var("RUSTVEL_TEST_DATABASE_URL").unwrap_or_else(|_| "sqlite::memory:".into());
    crate::connect(&url).await.unwrap();
    migrate::drop_all_tables().await.unwrap();
    migrations_run_and_roll_back().await;
    query_builder().await;
    models_and_relations().await;
    transactions().await;
    soft_deletes().await;
    events_scopes_and_hidden().await;
    advanced_queries().await;
    eager_loading_and_factories().await;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Comment {
    id: i64,
    commentable_type: String,
    commentable_id: i64,
    body: String,
}

impl Events for Comment {}

impl Model for Comment {
    const TABLE: &'static str = "comments";
    fn key(&self) -> i64 {
        self.id
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PostWithCount {
    id: i64,
    title: String,
    #[serde(default)]
    comments_count: i64,
}

async fn advanced_queries() {
    // upsert
    let rows = [json!({"key": "theme", "value": "light"}), json!({"key": "lang", "value": "en"})];
    table("settings").upsert(rows, &["key"], &["value"]).await.unwrap();
    table("settings").upsert([json!({"key": "theme", "value": "dark"})], &["key"], &["value"]).await.unwrap();
    assert_eq!(table("settings").count().await.unwrap(), 2);
    assert_eq!(table("settings").where_("key", "theme").value("value").await.unwrap(), Some(json!("dark")));

    // JSON columns
    table("settings")
        .where_("key", "lang")
        .update(json!({"meta": json!({"ui": {"size": 14}, "beta": true}).to_string()}))
        .await
        .unwrap();
    assert_eq!(table("settings").where_json("meta->ui->size", 14).count().await.unwrap(), 1);
    assert_eq!(table("settings").where_json("meta->ui->size", 15).count().await.unwrap(), 0);

    // subqueries, exists, unions, locks inside a transaction
    let with_posts = table("users").where_in_query("id", table("posts").select(&["user_id"])).count().await.unwrap();
    assert!(with_posts > 0);
    let without = table("users").where_not_in_query("id", table("posts").select(&["user_id"])).count().await.unwrap();
    assert_eq!(with_posts + without, table("users").count().await.unwrap());
    let names = table("users")
        .select(&["name"])
        .where_("admin", true)
        .union(table("tags").select(&["name"]), false)
        .get()
        .await
        .unwrap();
    assert!(names.len() >= 2);
    transaction(|| async { table("users").where_("id", 1).lock_for_update().first().await.map(|_| ()) }).await.unwrap();

    // whereHas, doesntHave, withCount, polymorphic
    let post = Post::query().order_by("id", "asc").first().await.unwrap().unwrap();
    for body in ["first", "second"] {
        Comment::create(json!({"commentable_type": "posts", "commentable_id": post.id, "body": body})).await.unwrap();
    }
    assert_eq!(post.morph_many::<Comment>("commentable").count().await.unwrap(), 2);
    let commented = Post::query()
        .where_has("comments", "commentable_id", |q| {
            q.where_("comments.commentable_type", "posts").where_("comments.body", "second")
        })
        .get()
        .await
        .unwrap();
    assert_eq!(commented.iter().map(|p| p.id).collect::<Vec<_>>(), [post.id]);
    assert_eq!(
        Post::query().doesnt_have("comments", "commentable_id").count().await.unwrap(),
        Post::query().count().await.unwrap() - 1
    );
    let counted = Post::query()
        .with_count("comments", "commentable_id")
        .order_by("posts.id", "asc")
        .cast::<PostWithCount>()
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(counted.comments_count, 2);

    // cursor pagination
    for n in 0..3 {
        table("posts").insert(json!({"user_id": 1, "title": format!("Extra {n}"), "votes": 0})).await.unwrap();
    }
    let first = Post::query().cursor_paginate(2, None).await.unwrap();
    assert_eq!(first.data.len(), 2);
    let second = Post::query().cursor_paginate(2, first.next_cursor).await.unwrap();
    assert!(second.data[0].id > first.data[1].id);
}

async fn events_scopes_and_hidden() {
    let tag = Tag::create(json!({"name": "  Rust Lang "})).await.unwrap();
    assert_eq!(tag.name, "rust lang", "creating() ran before the insert");
    tag.delete().await.unwrap();
    assert_eq!(TAGS_DELETED.load(std::sync::atomic::Ordering::SeqCst), 1);

    fn admins(q: crate::Query<User>) -> crate::Query<User> {
        q.where_("admin", true)
    }
    let admin_count = User::query().scope(admins).count().await.unwrap();
    assert_eq!(User::where_("admin", true).count().await.unwrap(), admin_count);
    let someone = User::first_where("admin", true).await.unwrap().unwrap();
    let public = someone.public();
    assert!(public.get("name").is_some() && public.get("admin").is_none() && public.get("updated_at").is_none());
    assert_eq!(User::find_many(vec![someone.id]).await.unwrap().len(), 1);
    assert!(User::count().await.unwrap() >= 1);
}

async fn soft_deletes() {
    let mut note = Note::create(json!({"body": "keep me"})).await.unwrap();
    let gone = Note::create(json!({"body": "bin me"})).await.unwrap();
    gone.delete().await.unwrap();
    assert_eq!(Note::query().count().await.unwrap(), 1);
    assert_eq!(Note::with_trashed().count().await.unwrap(), 2);
    let trashed = Note::only_trashed().get().await.unwrap();
    assert_eq!(trashed.len(), 1);
    assert!(trashed[0].trashed());
    assert!(Note::find(gone.id).await.unwrap().is_none());
    assert_eq!(
        Note::query().where_("body", "bin me").or_where("body", "keep me").count().await.unwrap(),
        1,
        "or-clauses stay inside the filter"
    );

    let mut back = trashed[0].clone();
    back.restore().await.unwrap();
    assert!(!back.trashed());
    assert_eq!(Note::query().count().await.unwrap(), 2);

    note.body = "edited".into();
    note.save().await.unwrap();
    note.force_delete().await.unwrap();
    assert_eq!(Note::with_trashed().count().await.unwrap(), 1);
}

async fn eager_loading_and_factories() {
    let unsaved = factory::<User>().count(2).make().unwrap();
    assert_eq!(unsaved[0].id, 0);
    let users =
        factory::<User>().count(3).sequence(|i| json!({ "name": format!("Writer {i}") })).create().await.unwrap();
    assert_eq!(users[2].name, "Writer 2");
    let admin = factory::<User>().state(json!({"admin": true})).create_one().await.unwrap();
    assert!(admin.admin);

    for (i, u) in users.iter().enumerate() {
        for n in 0..=i {
            Post::create(json!({"user_id": u.id, "title": format!("{} #{n}", u.name), "votes": n})).await.unwrap();
        }
    }
    let posts =
        Post::query().where_in("user_id", users.iter().map(|u| u.id)).order_by("id", "asc").get().await.unwrap();
    assert_eq!(posts.len(), 6);
    let authors = posts.load_belongs_to::<User>("user_id").await.unwrap();
    assert_eq!(authors.len(), 3);
    assert_eq!(authors.get(posts[5].user_id).unwrap().name, "Writer 2");

    let per_user = users.load_has_many::<Post>("user_id").await.unwrap();
    assert_eq!(per_user.of(users[0].id).len(), 1);
    assert_eq!(per_user.of(users[2].id).len(), 3);
    assert!(per_user.of(admin.id).is_empty());

    let tag = Tag::create(json!({"name": "eager"})).await.unwrap();
    posts[0].attach("post_tag", "post_id", "tag_id", vec![tag.id]).await.unwrap();
    posts[3].attach("post_tag", "post_id", "tag_id", vec![tag.id]).await.unwrap();
    let tags = posts.load_many_to_many::<Tag>("post_tag", "post_id", "tag_id").await.unwrap();
    assert_eq!(tags.of(posts[0].id)[0].name, "eager");
    assert_eq!(tags.of(posts[3].id).len(), 1);
    assert!(tags.of(posts[1].id).is_empty());
}

async fn migrations_run_and_roll_back() {
    let all = migrations();
    let ran = migrate::run(&all).await.unwrap();
    assert_eq!(ran, ["2026_01_01_000001_create_tables", "2026_01_02_000001_add_bio_to_users"], "sorted by name");
    assert!(migrate::run(&all).await.unwrap().is_empty(), "nothing left to run");

    assert_eq!(
        migrate::rollback(&all, 1).await.unwrap(),
        ["2026_01_02_000001_add_bio_to_users", "2026_01_01_000001_create_tables"]
    );
    assert!(!migrate::has_table("users").await.unwrap());

    migrate::run(&all[1..]).await.unwrap();
    migrate::run(&all).await.unwrap();
    let status = migrate::status(&all).await.unwrap();
    assert_eq!(
        status,
        [("2026_01_01_000001_create_tables".into(), Some(1)), ("2026_01_02_000001_add_bio_to_users".into(), Some(2))]
    );

    assert_eq!(migrate::fresh(&all).await.unwrap().len(), 2);
}

async fn query_builder() {
    table("users")
        .insert_many([
            json!({"name": "Ann", "admin": true}),
            json!({"name": "Bob", "admin": false}),
            json!({"name": "Cat", "admin": false}),
        ])
        .await
        .unwrap();
    let bob = table("users").where_("name", "Bob").first().await.unwrap().unwrap();
    assert_eq!(bob["name"], "Bob");

    let names = table("users").where_("admin", false).order_by("name", "desc").pluck("name").await.unwrap();
    assert_eq!(names, [json!("Cat"), json!("Bob")]);

    assert_eq!(table("users").count().await.unwrap(), 3);
    assert_eq!(table("users").where_in("name", ["Ann", "Cat"]).count().await.unwrap(), 2);
    assert_eq!(table("users").where_in("name", Vec::<String>::new()).count().await.unwrap(), 0);
    assert!(table("users").where_null("bio").exists().await.unwrap());
    assert_eq!(table("users").where_("bio", None::<String>).count().await.unwrap(), 3, "None means IS NULL");

    let grouped = table("users")
        .where_("admin", true)
        .or_where_group(|q| q.where_("name", "Bob").where_op("id", ">", 0))
        .count()
        .await
        .unwrap();
    assert_eq!(grouped, 2);

    let id = table("posts").insert_get_id(json!({"user_id": 1, "title": "First", "votes": 5})).await.unwrap();
    table("posts").insert(json!({"user_id": 1, "title": "Second", "votes": 15})).await.unwrap();
    assert_eq!(table("posts").sum("votes").await.unwrap(), 20.0);
    assert_eq!(table("posts").max("votes").await.unwrap(), Some(15.0));
    table("posts").where_("id", id).increment("votes", 3).await.unwrap();
    assert_eq!(table("posts").where_("id", id).value("votes").await.unwrap(), Some(json!(8)));

    let joined = table("posts")
        .select(&["posts.title", "users.name"])
        .join("users", "users.id", "=", "posts.user_id")
        .where_op("posts.votes", ">=", 8)
        .order_by("posts.id", "asc")
        .get()
        .await
        .unwrap();
    assert_eq!(joined.len(), 2);
    assert_eq!(joined[0]["name"], "Ann");
    // counting a grouped or distinct query counts its rows, not one group's members
    let authors = table("posts").select(&["user_id"]).distinct().get().await.unwrap().len() as i64;
    assert_eq!(table("posts").select(&["user_id"]).group_by(&["user_id"]).count().await.unwrap(), authors);
    assert_eq!(table("posts").select(&["user_id"]).distinct().count().await.unwrap(), authors);

    let page = table("users").order_by("id", "asc").paginate(2, 2).await.unwrap();
    assert_eq!((page.total, page.last_page, page.data.len(), page.from, page.to), (3, 2, 1, Some(3), Some(3)));

    assert_eq!(table("users").where_("name", "Cat").update(json!({"name": "Cathy"})).await.unwrap(), 1);
    let (sql, binds) = table("users").where_op("id", ">", 1).latest("id").limit(5).to_sql();
    let expected = match crate::driver() {
        crate::Driver::Postgres => r#"SELECT * FROM "users" WHERE "id" > $1 ORDER BY "id" DESC LIMIT 5"#,
        crate::Driver::MySql => "SELECT * FROM `users` WHERE `id` > ? ORDER BY `id` DESC LIMIT 5",
        crate::Driver::Sqlite => r#"SELECT * FROM "users" WHERE "id" > ? ORDER BY "id" DESC LIMIT 5"#,
    };
    assert_eq!(sql, expected);
    assert_eq!(binds, [json!(1)]);

    let mut seen = 0;
    table("users")
        .chunk(0, |rows| {
            seen += rows.len();
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(seen, 3, "a chunk size of 0 still ends");
    assert_eq!(table("users").where_group(|q| q).count().await.unwrap(), 3, "an empty group is left out");
}

#[test]
fn odd_page_numbers_dont_panic() {
    let (sql, _) = table("users").for_page(u64::MAX, 50).to_sql();
    assert!(sql.ends_with(&format!(" OFFSET {}", i64::MAX)), "{sql}");
    // only_trashed stays outside an or_where
    let (sql, _) = table("posts").without_deleted("deleted_at").only_trashed().where_("a", 1).or_where("a", 2).to_sql();
    assert!(sql.contains(r#"WHERE ("a" = "#) && sql.ends_with(r#") AND "posts"."deleted_at" IS NOT NULL"#), "{sql}");
    let page = crate::Page::new(vec![1], 1, 0, 0);
    assert_eq!((page.last_page, page.from, page.to), (1, Some(1), Some(1)));
}

async fn models_and_relations() {
    let mut dan = User::create(json!({"name": "Dan"})).await.unwrap();
    assert!(dan.id > 0);
    assert!(!dan.admin, "SQLite's 0 reads as false");
    assert!(dan.created_at.as_deref().is_some_and(|t| t.len() == 19));

    dan.update(json!({"admin": true})).await.unwrap();
    assert!(User::find_or_fail(dan.id).await.unwrap().admin);

    let missing = User::find_or_fail(9999).await.unwrap_err();
    assert!(matches!(missing, Error::NotFound(_)));
    assert!(std::error::Error::source(&missing).unwrap().is::<rustvel_core::NotFound>());

    let mut post = Post { id: 0, user_id: dan.id, title: "Hello".into(), votes: 0, tags: Some(vec!["rust".into()]) };
    post.save().await.unwrap();
    assert!(post.id > 0);
    assert_eq!(post.tags.as_deref(), Some(&["rust".to_string()][..]), "JSON text reads back as a list");

    let author: User = post.belongs_to::<User>("user_id").first_or_fail().await.unwrap();
    assert_eq!(author.name, "Dan");
    assert_eq!(dan.has_many::<Post>("user_id").count().await.unwrap(), 1);

    let rust = Tag::first_or_create(json!({"name": "rust"})).await.unwrap();
    let web = Tag::create(json!({"name": "web"})).await.unwrap();
    assert_eq!(Tag::first_or_create(json!({"name": "rust"})).await.unwrap().id, rust.id);
    post.attach("post_tag", "post_id", "tag_id", vec![rust.id, web.id, rust.id]).await.unwrap();
    let tags =
        post.belongs_to_many::<Tag>("post_tag", "post_id", "tag_id").order_by("tags.name", "asc").get().await.unwrap();
    assert_eq!(tags.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["rust", "web"]);
    post.detach("post_tag", "post_id", "tag_id", vec![web.id]).await.unwrap();
    assert_eq!(post.belongs_to_many::<Tag>("post_tag", "post_id", "tag_id").count().await.unwrap(), 1);

    dan.delete().await.unwrap();
    assert!(Post::find(post.id).await.unwrap().is_none(), "foreign keys cascade on SQLite too");
}

async fn transactions() {
    let before = User::query().count().await.unwrap();
    let failed: crate::Result<()> = transaction(|| async {
        User::create(json!({"name": "Eve"})).await?;
        Err(Error::Decode("stop".into()))
    })
    .await;
    assert!(failed.is_err());
    assert_eq!(User::query().count().await.unwrap(), before, "rolled back");

    transaction(|| async {
        User::create(json!({"name": "Fay"})).await?;
        transaction(|| async { User::create(json!({"name": "Gus"})).await.map(|_| ()) }).await
    })
    .await
    .unwrap();
    assert_eq!(User::query().count().await.unwrap(), before + 2);

    // raw SQL inside a transaction uses it too (on a one-connection pool it used to wait forever)
    let failed: crate::Result<()> = transaction(|| async {
        crate::conn::execute_raw("INSERT INTO users (name) VALUES ('Raw')").await?;
        Err(Error::Decode("stop".into()))
    })
    .await;
    assert!(failed.is_err());
    assert_eq!(User::query().count().await.unwrap(), before + 2, "raw insert rolled back");
}
