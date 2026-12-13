use rustvel::prelude::*;

/// Routes: `route::resource("/posts", PostController)` in routes/web.rs.
pub struct PostController;

impl Controller for PostController {
    async fn index(&self, _req: Request) -> Result {
        text("all posts")
    }

    async fn create(&self, _req: Request) -> Result {
        text("a form for a new one")
    }

    async fn store(&self, req: Request) -> Result {
        let _data = req.validate_with(&[("name", "required|max:255")]).await?;
        redirect(route("posts.index", ())).with("status", "Saved.")
    }

    async fn show(&self, req: Request) -> Result {
        text(format!("post {}", req.param("post").unwrap_or_default()))
    }

    async fn edit(&self, req: Request) -> Result {
        text(format!("edit post {}", req.param("post").unwrap_or_default()))
    }

    async fn update(&self, req: Request) -> Result {
        let id = req.param("post").unwrap_or_default().to_string();
        redirect(route("posts.show", id.as_str())).with("status", "Updated.")
    }

    async fn destroy(&self, _req: Request) -> Result {
        redirect(route("posts.index", ())).with("status", "Deleted.")
    }
}
