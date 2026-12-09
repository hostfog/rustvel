use std::future::Future;
use std::sync::Arc;

use axum::extract::Request;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::MethodRouter;

/// Code that runs around a route. Any `async fn(Request, Next) -> impl IntoResponse` is one:
///
/// ```ignore
/// async fn auth(req: HttpRequest, next: Next) -> Result {
///     if req.headers().contains_key("authorization") {
///         Ok(next.run(req).await)
///     } else {
///         Err(abort(401))
///     }
/// }
/// ```
pub trait Middleware: Clone + Send + Sync + 'static {
    fn handle(&self, req: Request, next: Next) -> impl Future<Output = Response> + Send;

    /// The name `route:list` shows.
    fn name(&self) -> String {
        short_name::<Self>()
    }
}

impl<F, Fut, Out> Middleware for F
where
    F: Fn(Request, Next) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Out> + Send + 'static,
    Out: IntoResponse,
{
    fn handle(&self, req: Request, next: Next) -> impl Future<Output = Response> + Send {
        let fut = self(req, next);
        async move { fut.await.into_response() }
    }
}

/// A middleware with its type erased, so routes can keep a list of them.
#[derive(Clone)]
pub(crate) struct Layer {
    pub(crate) name: String,
    apply: Arc<dyn Fn(MethodRouter) -> MethodRouter + Send + Sync>,
}

impl Layer {
    pub(crate) fn new<M: Middleware>(m: M) -> Self {
        let name = m.name();
        let apply = move |router: MethodRouter| {
            let m = m.clone();
            router.layer(axum::middleware::from_fn(move |req: Request, next: Next| {
                let m = m.clone();
                async move { m.handle(req, next).await }
            }))
        };
        Self { name, apply: Arc::new(apply) }
    }

    pub(crate) fn apply(&self, router: MethodRouter) -> MethodRouter {
        (self.apply)(router)
    }
}

/// `app::middleware::auth` → `auth`, for `route:list`.
pub(crate) fn short_name<T>() -> String {
    let full = std::any::type_name::<T>();
    let base = full.split('<').next().unwrap_or(full);
    base.rsplit("::").next().unwrap_or(base).to_string()
}
