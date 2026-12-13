# Authorization

Gates decide who may do what, in one place.

```rust
// routes/console.rs, at start
gate::define("update-post", |user, post| async move { post["user_id"].as_i64() == user });
gate::define("see-reports", |user, _| async move { has_role(user, "accountant").await });

// admins may do anything
gate::before(|user| async move { is_admin(user).await.then_some(true) });
```

A check gets the signed-in user's id (`None` for guests) and whatever you pass, as JSON: a model works.

## In handlers

```rust
let post = req.model::<Post>().await?;
gate::authorize("update-post", &post).await?;            // 403 "This action is unauthorized." if not

if gate::allows("see-reports", ()).await { ... }
gate::denies("update-post", &post).await;
gate::ensure(post.user_id == me)?;                       // a plain condition, same 403
gate::for_user(Some(7), "see-reports", ()).await;        // in jobs, where nobody is signed in
```

## On routes

```rust
route::get("/reports", reports).middleware(can("see-reports"));
route::put("/posts/{post}", update).middleware(can("update-post"));   // gets {"post": "42"}
```

`can` passes the route's parameters as JSON. An ability nobody defined is denied.

## Policies

Group a model's checks in its own module and register them at start:

```rust
pub mod post_policy {
    use rustvel::prelude::*;

    pub fn register() {
        gate::define("view-post", |_, post| async move { post["published"] == true });
        gate::define("update-post", |user, post| async move { post["user_id"].as_i64() == user });
        gate::define("delete-post", |user, post| async move { post["user_id"].as_i64() == user });
    }
}
```

## In views

Pass the answer in: `view("posts.show", context! { post, can_edit => gate::allows("update-post", &post).await })`, then `{% if can_edit %}`.

## Policies

A policy keeps one model's rules together. Anything it doesn't allow is denied.

```rust
pub struct PostPolicy;

impl Policy<Post> for PostPolicy {
    async fn before(&self, user: Option<i64>, _ability: &str) -> Option<bool> {
        (user == Some(1)).then_some(true)          // the owner of the site may do anything
    }

    async fn view_any(&self, _user: Option<i64>) -> bool { true }
    async fn view(&self, _user: Option<i64>, post: &Post) -> bool { post.published }
    async fn create(&self, user: Option<i64>) -> bool { user.is_some() }
    async fn update(&self, user: Option<i64>, post: &Post) -> bool { user == Some(post.user_id) }
    async fn delete(&self, user: Option<i64>, post: &Post) -> bool { user == Some(post.user_id) }
}

// at boot
gate::policy::<Post, _>(PostPolicy);
```

In handlers, the policy is found from the value's type:

```rust
gate::authorize("update", &post).await?;          // 403 unless PostPolicy::update says yes
gate::authorize_for::<Post>("create").await?;     // abilities without a model
if gate::allows("delete", &post).await { ... }
```

A policy's abilities are also gate abilities named `<ability>-<model>`: `update-post`, `view-any-post`. Use
those in views and middleware: `@can("update-post", post)`, `.middleware(can("create-post"))`. Abilities of your
own go through `Policy::other` and `gate::policy_ability::<Post, _>("publish", PostPolicy)`.

`rustvel make:policy PostPolicy` writes one.
