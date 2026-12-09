# Models

A model is a struct for a table:

```rust
#[derive(Debug, Clone, Model, Serialize, Deserialize)]
pub struct Post {
    pub id: i64,
    pub user_id: i64,
    pub title: String,
    pub published: bool,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}
```

The table is the name in snake case, plural: `Post` → `posts`, `BlogPost` → `blog_posts`, `Category` → `categories`. Change it with `#[model(table = "articles")]`, and the key with `#[model(key = "post_id")]`. When the struct has `created_at` and `updated_at`, they're filled in.

`rustvel make:model Post --migration` writes the model and its migration.

## Field types

Fields read as the type you declare: numbers, `bool` (even from SQLite's 0/1), `String`, `Option<_>` for nullable columns, `DateTime` for dates and times, lists and structs from JSON columns, and enums through serde:

```rust
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status { Draft, Published }

#[derive(Model, Serialize, Deserialize)]
pub struct Post {
    pub id: i64,
    pub status: Status,
    pub tags: Vec<String>,                 // a json column
    pub published_at: Option<DateTime>,
}

post.published_at.is_some_and(|d| d.is_past());
```

`DateTime` has `now()`, `parse()`, `add_days()`, `add_seconds()`, `is_past()`, `is_future()`, `date()` and prints as `2026-11-30 18:55:00`.

## Hidden fields

```rust
#[derive(Model, Serialize, Deserialize)]
#[model(hidden = "password, remember_token")]
pub struct User { /* ... */ }

json(user.public())        // everything but the hidden fields
```

## Reading

```rust
let all = Post::all().await?;
let post = Post::find(1).await?;                    // Option<Post>
let post = Post::find_or_fail(1).await?;            // a 404 when returned from a handler
let mine = Post::query().where_("user_id", me).latest("id").get().await?;
let page = Post::query().paginate(15, page).await?;
```

`Post::query()` is the full query builder, reading rows as `Post`. Shortcuts: `Post::where_("published", true)`, `Post::first_where("slug", slug)`, `Post::find_many(vec![1, 2])`, `Post::count()`.

## Scopes

Name a piece of query once and use it anywhere:

```rust
impl Post {
    pub fn published(q: Query<Post>) -> Query<Post> {
        q.where_not_null("published_at").where_op("published_at", "<=", rustvel::core::time::now())
    }
}

let posts = Post::query().scope(Post::published).latest("published_at").get().await?;
```

## Events

Run code around saving and deleting. Add `events` to the model's attributes and implement `Events`:

```rust
#[derive(Model, Serialize, Deserialize)]
#[model(events)]
pub struct Post { pub id: i64, pub title: String, pub slug: String }

impl Events for Post {
    fn creating(attributes: &mut Map<String, Value>) {
        let slug = attributes["title"].as_str().unwrap_or_default().to_lowercase().replace(' ', "-");
        attributes.insert("slug".into(), slug.into());
    }

    async fn deleted(&self) -> rustvel::db::Result<()> {
        cache::forget(&format!("post:{}", self.id)).await;
        Ok(())
    }
}
```

`creating` and `updating` can change the values before they're written; `created`, `updated` and `deleted` run after. They run for `create`, `save`, `update` and `delete` on a model, not for bulk `Query::update` or `Query::delete`.

## Writing

```rust
let post = Post::create(json_value!({ "user_id": 1, "title": "Hello" })).await?;

let mut post = Post::find_or_fail(1).await?;
post.title = "New title".into();
post.save().await?;                                 // updates; a model with id 0 is inserted

post.update(json_value!({ "published": true })).await?;
post.delete().await?;
Post::destroy(vec![1, 2, 3]).await?;
let tag = Tag::first_or_create(json_value!({ "name": "rust" })).await?;
post.refresh().await?;
```

## Relations

```rust
impl Post {
    pub fn author(&self) -> Query<User> {
        self.belongs_to::<User>("user_id")
    }
    pub fn comments(&self) -> Query<Comment> {
        self.has_many::<Comment>("post_id")
    }
    pub fn tags(&self) -> Query<Tag> {
        self.belongs_to_many::<Tag>("post_tag", "post_id", "tag_id")
    }
}

let author = post.author().first_or_fail().await?;
let recent = post.comments().latest("id").limit(5).get().await?;
post.attach("post_tag", "post_id", "tag_id", vec![rust.id, web.id]).await?;
post.detach("post_tag", "post_id", "tag_id", vec![web.id]).await?;
```

Relations are queries, so they're loaded when you ask and can be narrowed first. To avoid one query per row in a list, load the related rows in one go with `where_in` on the ids.

## Eager loading

Loading a relation inside a loop runs one query per row. Load it for the whole list instead, one query per relation:

```rust
let posts = Post::query().latest("id").limit(20).get().await?;
let authors = posts.load_belongs_to::<User>("user_id").await?;
let comments = posts.load_has_many::<Comment>("post_id").await?;
let tags = posts.load_many_to_many::<Tag>("post_tag", "post_id", "tag_id").await?;

for post in &posts {
    let author = authors.get(post.user_id);        // Option<&User>
    let count = comments.of(post.id).len();        // &[Comment]
    let names: Vec<&str> = tags.of(post.id).iter().map(|t| t.name.as_str()).collect();
}
```

Three queries for any number of posts, where loading each would take sixty.

## Soft deletes

Give the model a `deleted_at` field (and the table `t.soft_deletes()`):

```rust
#[derive(Debug, Clone, Model, Serialize, Deserialize)]
pub struct Post {
    pub id: i64,
    pub title: String,
    pub deleted_at: Option<String>,
}

post.delete().await?;                   // sets deleted_at; queries leave the row out from now on
Post::with_trashed().get().await?;      // deleted ones too
Post::only_trashed().get().await?;
post.trashed();
post.restore().await?;
post.force_delete().await?;             // gone for good
```

## Factories and fake data

```rust
impl Factory for Post {
    fn definition() -> Value {
        json_value!({ "user_id": 1, "title": fake::title(), "body": fake::paragraph(), "published": fake::boolean() })
    }
}

let posts = factory::<Post>().count(20).create().await?;
let draft = factory::<Post>().state(json_value!({ "published": false })).create_one().await?;
let numbered = factory::<Post>().count(3).sequence(|i| json_value!({ "title": format!("Part {}", i + 1) })).create().await?;
let unsaved = factory::<Post>().count(5).make()?;
```

`fake::` has `name`, `first_name`, `last_name`, `username`, `email`, `unique_email`, `word`, `words(n)`, `sentence`, `paragraph`, `paragraphs(n)`, `title`, `slug`, `company`, `city`, `country`, `street_address`, `postcode`, `phone`, `url`, `hex_color`, `uuid`, `number(min, max)`, `float(min, max)`, `boolean`, `element(&list)`, `date` and `datetime`. Emails are at `example.com` and phone numbers in the range kept for fiction, so nothing reaches a real person. `fake::seed(n)` makes runs repeatable.

For API responses with a shape of their own, use [API resources](api-resources.html).

## Casts

Most casts are just field types: `bool`, `DateTime`, `f64`, and any `Serialize` struct, `Vec` or map
(stored as JSON text). Enums are serde enums. Casts that change what's stored:

```rust
#[derive(Model, Serialize, Deserialize)]
struct User {
    id: i64,
    #[serde(with = "casts::encrypted")]
    phone: String,                       // encrypted with APP_KEY
    #[serde(with = "casts::encrypted_option", default)]
    two_factor_secret: Option<String>,
    #[serde(with = "casts::comma_list", default)]
    tags: Vec<String>,                   // "rust,web"
    settings: Settings,                  // a struct, stored as JSON
}
```

Create rows from the struct (`User::create(&user)`) so the casts apply; a `json!` map is stored as written.
`rustvel make:cast Lowercase` writes your own.

## Accessors and appended values

Accessors are plain methods. To include their values in `public()` (and API responses), name them in `appends`:

```rust
#[derive(Model, Serialize, Deserialize)]
#[model(hidden = "password", appends = "full_name")]
struct User { id: i64, first_name: String, last_name: String, password: String }

impl User {
    fn full_name(&self) -> String {
        format!("{} {}", self.first_name, self.last_name)
    }
}
```

## Observers

`rustvel make:observer PostObserver` writes the model's events in their own file and adds `events` to its
`#[model(...)]`.
