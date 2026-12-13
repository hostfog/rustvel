//! Posts kept in memory, to show a resource controller before the database layer exists.

use std::sync::Mutex;

use rustvel::prelude::*;

#[derive(Clone)]
struct Post {
    id: u32,
    title: String,
}

#[derive(Default)]
pub struct PostController {
    posts: Mutex<Vec<Post>>,
}

impl PostController {
    fn find(&self, req: &Request) -> Option<Post> {
        let id: u32 = req.param("post")?.parse().ok()?;
        self.posts.lock().unwrap().iter().find(|p| p.id == id).cloned()
    }
}

impl Controller for PostController {
    async fn index(&self, _req: Request) -> Result {
        let posts = self.posts.lock().unwrap().clone();
        let items: String = posts
            .iter()
            .map(|p| format!(r#"<li><a href="{}">{}</a></li>"#, route("posts.show", p.id), e(&p.title)))
            .collect();
        let body = if items.is_empty() { "<p>No posts yet.</p>".to_string() } else { format!("<ul>{items}</ul>") };
        page("Posts", &format!(r#"{body}<a href="{}">Write a post</a>"#, route("posts.create", ())))
    }

    async fn create(&self, _req: Request) -> Result {
        page("New post", &form(&route("posts.store", ()), "", None))
    }

    async fn store(&self, req: Request) -> Result {
        let title = req.input("title").unwrap_or_default().trim().to_string();
        abort_if!(title.is_empty(), 422, "The title is required");
        let id = {
            let mut posts = self.posts.lock().unwrap();
            let id = posts.last().map_or(1, |p| p.id + 1);
            posts.push(Post { id, title });
            id
        };
        redirect(route("posts.show", id))
    }

    async fn show(&self, req: Request) -> Result {
        let Some(post) = self.find(&req) else { abort!(404) };
        let delete = format!(
            r#"<form method="post" action="{}"><input type="hidden" name="_method" value="DELETE"><button>Delete</button></form>"#,
            route("posts.destroy", post.id)
        );
        let links = format!(
            r#"<a href="{}">Edit</a> · <a href="{}">All posts</a>"#,
            route("posts.edit", post.id),
            route("posts.index", ())
        );
        page(&post.title, &format!("{links}{delete}"))
    }

    async fn edit(&self, req: Request) -> Result {
        let Some(post) = self.find(&req) else { abort!(404) };
        page("Edit post", &form(&route("posts.update", post.id), &post.title, Some("PUT")))
    }

    async fn update(&self, req: Request) -> Result {
        let Some(post) = self.find(&req) else { abort!(404) };
        let title = req.input("title").unwrap_or_default().trim().to_string();
        abort_if!(title.is_empty(), 422, "The title is required");
        if let Some(p) = self.posts.lock().unwrap().iter_mut().find(|p| p.id == post.id) {
            p.title = title;
        }
        redirect(route("posts.show", post.id))
    }

    async fn destroy(&self, req: Request) -> Result {
        let Some(post) = self.find(&req) else { abort!(404) };
        self.posts.lock().unwrap().retain(|p| p.id != post.id);
        redirect(route("posts.index", ()))
    }
}

fn form(action: &str, title: &str, method: Option<&str>) -> String {
    let spoof = method.map(|m| format!(r#"<input type="hidden" name="_method" value="{m}">"#)).unwrap_or_default();
    format!(
        r#"<form method="post" action="{action}">{spoof}<input name="title" value="{}" required autofocus> <button>Save</button></form>"#,
        e(title)
    )
}

fn page(title: &str, body: &str) -> Result {
    html(format!(
        "<!doctype html><meta charset=utf-8><title>{t}</title>\
         <body style=\"font-family:system-ui,sans-serif;max-width:640px;margin:40px auto;padding:0 16px\">\
         <h1>{t}</h1>{body}",
        t = e(title)
    ))
}

/// Escapes text for HTML. Views will do this for you once `rustvel-view` lands.
fn e(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
