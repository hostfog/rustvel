//! Resource controllers: one call registers the seven usual routes.
//!
//! | Method    | Path              | Action  | Name          |
//! |-----------|-------------------|---------|---------------|
//! | GET       | /posts            | index   | posts.index   |
//! | GET       | /posts/create     | create  | posts.create  |
//! | POST      | /posts            | store   | posts.store   |
//! | GET       | /posts/{post}     | show    | posts.show    |
//! | GET       | /posts/{post}/edit| edit    | posts.edit    |
//! | PUT/PATCH | /posts/{post}     | update  | posts.update  |
//! | DELETE    | /posts/{post}     | destroy | posts.destroy |

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::http::Method;
use axum::routing;
use rustvel_http::{abort, Request, Result};

use crate::middleware::{Layer, Middleware};
use crate::route::{add, controller_name, join};

/// A controller for a resource. Write only the actions you need; the rest answer 404.
///
/// ```ignore
/// pub struct PostController;
///
/// impl Controller for PostController {
///     async fn index(&self, _req: Request) -> Result {
///         json(["first post"])
///     }
/// }
/// ```
pub trait Controller: Send + Sync + 'static {
    fn index(&self, _req: Request) -> impl Future<Output = Result> + Send {
        async { Err(abort(404)) }
    }
    fn create(&self, _req: Request) -> impl Future<Output = Result> + Send {
        async { Err(abort(404)) }
    }
    fn store(&self, _req: Request) -> impl Future<Output = Result> + Send {
        async { Err(abort(404)) }
    }
    fn show(&self, _req: Request) -> impl Future<Output = Result> + Send {
        async { Err(abort(404)) }
    }
    fn edit(&self, _req: Request) -> impl Future<Output = Result> + Send {
        async { Err(abort(404)) }
    }
    fn update(&self, _req: Request) -> impl Future<Output = Result> + Send {
        async { Err(abort(404)) }
    }
    fn destroy(&self, _req: Request) -> impl Future<Output = Result> + Send {
        async { Err(abort(404)) }
    }
}

const ACTIONS: [&str; 7] = ["index", "create", "store", "show", "edit", "update", "destroy"];

/// Registers a resource controller. The routes are added when the statement ends, so options can be chained:
///
/// ```ignore
/// route::resource("/photos", PhotoController).only(&["index", "show"]);
/// route::resource("/users", UserController).except(&["create", "edit"]).parameter("id");
/// ```
pub fn resource<C: Controller>(path: &str, controller: C) -> PendingResource<C> {
    PendingResource {
        path: path.to_string(),
        controller: Some(controller),
        actions: ACTIONS.to_vec(),
        parameter: None,
        names: None,
        layers: Vec::new(),
    }
}

/// Like [`resource`] without `create` and `edit`, which only HTML forms need.
pub fn api_resource<C: Controller>(path: &str, controller: C) -> PendingResource<C> {
    resource(path, controller).except(&["create", "edit"])
}

pub struct PendingResource<C: Controller> {
    path: String,
    controller: Option<C>,
    actions: Vec<&'static str>,
    parameter: Option<String>,
    names: Option<String>,
    layers: Vec<Layer>,
}

impl<C: Controller> PendingResource<C> {
    pub fn only(mut self, actions: &[&str]) -> Self {
        self.actions.retain(|a| actions.contains(a));
        self
    }

    pub fn except(mut self, actions: &[&str]) -> Self {
        self.actions.retain(|a| !actions.contains(a));
        self
    }

    /// The route parameter's name. By default it's the singular of the last path segment: `/posts` → `{post}`.
    pub fn parameter(mut self, name: &str) -> Self {
        self.parameter = Some(name.to_string());
        self
    }

    /// The route name prefix. By default it's the path's segments joined with dots: `/admin/posts` → `admin.posts`.
    pub fn names(mut self, prefix: &str) -> Self {
        self.names = Some(prefix.to_string());
        self
    }

    pub fn middleware<M: Middleware>(mut self, m: M) -> Self {
        self.layers.push(Layer::new(m));
        self
    }

    fn register(&mut self, controller: Arc<C>) {
        let base = join("", &self.path);
        let last = base.rsplit('/').next().unwrap_or_default();
        let param = self.parameter.clone().unwrap_or_else(|| singular(last));
        // `/posts/{post}/comments` is named `posts.comments`, leaving out the parameters.
        let names = self.names.clone().unwrap_or_else(|| {
            base.split('/').filter(|p| !p.is_empty() && !p.starts_with('{')).collect::<Vec<_>>().join(".")
        });
        let member = join(&base, &format!("{{{param}}}"));
        let label = controller_name::<C>();

        for &action in &self.actions {
            let handler = handler(&controller, action);
            let (methods, path, router) = match action {
                "index" => (vec![Method::GET], base.clone(), routing::get(handler)),
                "create" => (vec![Method::GET], join(&base, "create"), routing::get(handler)),
                "store" => (vec![Method::POST], base.clone(), routing::post(handler)),
                "show" => (vec![Method::GET], member.clone(), routing::get(handler)),
                "edit" => (vec![Method::GET], join(&member, "edit"), routing::get(handler)),
                "update" => {
                    (vec![Method::PUT, Method::PATCH], member.clone(), routing::put(handler.clone()).patch(handler))
                }
                "destroy" => (vec![Method::DELETE], member.clone(), routing::delete(handler)),
                _ => continue,
            };
            let mut route =
                add(methods, &path, format!("{label}::{action}"), router).name(&format!("{names}.{action}"));
            for layer in &self.layers {
                route = route.layer(layer.clone());
            }
        }
    }
}

impl<C: Controller> Drop for PendingResource<C> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            return;
        }
        if let Some(controller) = self.controller.take() {
            self.register(Arc::new(controller));
        }
    }
}

/// A handler that runs one action on a shared controller.
fn handler<C: Controller>(
    controller: &Arc<C>,
    action: &'static str,
) -> impl Fn(Request) -> Pin<Box<dyn Future<Output = Result> + Send>> + Clone + Send + Sync + 'static {
    let controller = controller.clone();
    move |req: Request| {
        let c = controller.clone();
        Box::pin(async move {
            match action {
                "index" => c.index(req).await,
                "create" => c.create(req).await,
                "store" => c.store(req).await,
                "show" => c.show(req).await,
                "edit" => c.edit(req).await,
                "update" => c.update(req).await,
                "destroy" => c.destroy(req).await,
                _ => Err(abort(404)),
            }
        })
    }
}

/// A plain English singular, good enough for route parameters: `posts` → `post`, `categories` → `category`.
fn singular(word: &str) -> String {
    if let Some(stem) = word.strip_suffix("ies") {
        format!("{stem}y")
    } else if let Some(stem) = word.strip_suffix("sses").or_else(|| word.strip_suffix("xes")) {
        format!("{stem}{}", if word.ends_with("sses") { "ss" } else { "x" })
    } else if word.ends_with("ss") {
        word.to_string()
    } else {
        word.strip_suffix('s').unwrap_or(word).to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::singular;

    #[test]
    fn singulars() {
        assert_eq!(singular("posts"), "post");
        assert_eq!(singular("categories"), "category");
        assert_eq!(singular("boxes"), "box");
        assert_eq!(singular("addresses"), "address");
        assert_eq!(singular("houses"), "house");
        assert_eq!(singular("glass"), "glass");
        assert_eq!(singular("sheep"), "sheep");
    }
}
