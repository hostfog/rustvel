# Controllers

A controller is a module of handler functions, or a struct implementing `Controller` for resource routes.

```sh
rustvel make:controller Post            # src/controllers/post_controller.rs with one function
rustvel make:controller Post --resource # a PostController with all seven actions
```

```rust
use rustvel::prelude::*;

pub struct PostController;

impl Controller for PostController {
    async fn index(&self, req: Request) -> Result {
        let page = req.query("page").and_then(|p| p.parse().ok()).unwrap_or(1);
        let posts = Post::query().latest("id").paginate(15, page).await?;
        view("posts.index", context! { posts })
    }

    async fn store(&self, req: Request) -> Result {
        let input: StorePost = req.validate().await?;
        let post = Post::create(&input).await?;
        redirect(route("posts.show", post.id)).with("status", "Post saved.")
    }

    async fn show(&self, req: Request) -> Result {
        let id = req.param("post").and_then(|p| p.parse().ok()).unwrap_or(0);
        view("posts.show", context! { post => Post::find_or_fail(id).await? })
    }
}
```

Actions you don't write answer 404. A controller can hold state (a client, a cache): it's created once and shared.
