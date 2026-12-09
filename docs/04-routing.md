# Routing

Routes live in `routes/web.rs` and `routes/api.rs`:

```rust
use rustvel::prelude::*;

pub fn web() {
    route::get("/", home_controller::index).name("home");
    route::post("/contact", contact_controller::send);
    route::put("/profile", profile_controller::update);
    route::patch("/profile", profile_controller::update);
    route::delete("/account", account_controller::destroy);
    route::any("/webhook", webhook_controller::handle);
    route::redirect("/blog", "/posts");
}
```

A handler is any async function axum accepts. Most take a `Request` and return a `Result`:

```rust
pub async fn show(req: Request) -> Result {
    let id = req.param("post").unwrap_or_default();
    text(format!("Post {id}"))
}
```

## Parameters

```rust
route::get("/posts/{post}/comments/{comment}", comments::show);
// req.param("post"), req.param("comment")
```

## Route model binding

Ask the request for the model the route names; it's found by id, or the response is a 404:

```rust
route::get("/posts/{post}", posts::show);

pub async fn show(req: Request) -> Result {
    let post = req.model::<Post>().await?;
    view("posts.show", context! { post })
}
```

The parameter is the model's table in the singular (`posts` → `{post}`), else `{id}`, else the route's only parameter. Soft-deleted rows aren't found.

## Named routes and URLs

```rust
route::get("/posts/{post}", posts::show).name("posts.show");

route("posts.show", 42)          // "/posts/42"
route("home", ())                // "/"
route("posts.comment", [7, 3])   // two parameters
redirect(route("posts.show", post.id))
```

In views: `{{ route('posts.show', post.id) }}`. An unknown name logs an error and returns `#`.

## Groups

Groups share a path prefix, a name prefix and middleware, and nest:

```rust
route::prefix("/admin").name("admin.").middleware(auth::authenticate).group(|| {
    route::get("/", admin::dashboard).name("dashboard");          // admin.dashboard, /admin
    route::middleware(ensure_admin).group(|| {
        route::resource("/users", UserController);                // admin.users.index ...
    });
});
```

## Resource controllers

One line, seven routes:

| Method | Path | Action | Name |
|---|---|---|---|
| GET | /posts | index | posts.index |
| GET | /posts/create | create | posts.create |
| POST | /posts | store | posts.store |
| GET | /posts/{post} | show | posts.show |
| GET | /posts/{post}/edit | edit | posts.edit |
| PUT/PATCH | /posts/{post} | update | posts.update |
| DELETE | /posts/{post} | destroy | posts.destroy |

```rust
route::resource("/posts", PostController);
route::resource("/photos", PhotoController).only(&["index", "show"]);
route::resource("/users", UserController).except(&["create", "edit"]).parameter("id");
route::api_resource("/tags", TagController);   // without create and edit
```

## Web, API and plain routes

```rust
App::new()
    .web(routes::web)      // session, CSRF, flash, old input
    .api(routes::api)      // under /api, no session: use tokens
    .routes(routes::other) // nothing added
```

## Form method spoofing

HTML forms only send GET and POST. Add a `_method` field for PUT, PATCH or DELETE:

```html
<form method="post" action="{{ route('posts.destroy', post.id) }}">
  {{ csrf_field() }}{{ method_field('DELETE') }}
  <button>Delete</button>
</form>
```

## Signed URLs

Links that prove the app made them, and stop working after a while if you say so:

```rust
route::get("/unsubscribe/{user}", unsubscribe).name("unsubscribe").middleware(signed);

let link = signed_route("unsubscribe", user.id, Some(7 * 24 * 3600));   // a week
let link = signed_route("download", file.id, None);                     // never expires
```

A changed or expired link gets a 403 "Invalid signature.".

## Listing routes

```sh
rustvel route:list
```

Two routes with the same name, or the same path and method, stop the app at start with a clear message.
