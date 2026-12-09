//! The `route::` functions a routes file calls.
//!
//! ```ignore
//! pub fn web() {
//!     route::get("/", home::index).name("home");
//!     route::middleware(auth).group(|| {
//!         route::resource("/posts", PostController);
//!     });
//! }
//! ```
//!
//! They record routes into the table [`collect`] is building, so they only work inside it (which `App::routes` does).

use std::cell::RefCell;

use axum::handler::Handler;
use axum::http::Method;
use axum::routing::{self, MethodRouter};

use crate::middleware::{short_name, Layer, Middleware};
use crate::RouteTable;

pub use crate::resource::{api_resource, resource};

pub(crate) struct Route {
    /// Empty for a route that answers any method.
    pub(crate) methods: Vec<Method>,
    pub(crate) path: String,
    pub(crate) name: Option<String>,
    pub(crate) action: String,
    pub(crate) handler: MethodRouter,
    pub(crate) layers: Vec<Layer>,
    name_prefix: String,
}

#[derive(Clone, Default)]
struct Group {
    prefix: String,
    name: String,
    layers: Vec<Layer>,
}

#[derive(Default)]
struct Builder {
    routes: Vec<Route>,
    groups: Vec<Group>,
}

thread_local! {
    static BUILDER: RefCell<Option<Builder>> = const { RefCell::new(None) };
}

/// Runs `define` and returns the routes it registered.
pub fn collect(define: impl FnOnce()) -> RouteTable {
    let outer = BUILDER.with(|b| b.borrow_mut().replace(Builder::default()));
    define();
    let builder = BUILDER.with(|b| std::mem::replace(&mut *b.borrow_mut(), outer)).unwrap_or_default();
    RouteTable::new(builder.routes)
}

fn with_builder<R>(f: impl FnOnce(&mut Builder) -> R) -> R {
    BUILDER.with(|b| {
        let mut b = b.borrow_mut();
        let builder = b.as_mut().expect("route:: functions can only be called while the app loads its routes");
        f(builder)
    })
}

/// Joins path pieces into one clean path: `("/admin/", "/users")` → `/admin/users`.
pub(crate) fn join(prefix: &str, path: &str) -> String {
    let joined: Vec<&str> = prefix.split('/').chain(path.split('/')).filter(|s| !s.is_empty()).collect();
    format!("/{}", joined.join("/"))
}

pub(crate) fn add(methods: Vec<Method>, path: &str, action: String, handler: MethodRouter) -> RouteRef {
    with_builder(|b| {
        let group = b.groups.iter().fold(Group::default(), |acc, g| Group {
            prefix: join(&acc.prefix, &g.prefix),
            name: acc.name + &g.name,
            layers: [acc.layers, g.layers.clone()].concat(),
        });
        b.routes.push(Route {
            methods,
            path: join(&group.prefix, path),
            name: None,
            action,
            handler,
            layers: group.layers,
            name_prefix: group.name,
        });
        RouteRef { index: b.routes.len() - 1 }
    })
}

/// A route just registered, to name it or give it its own middleware.
pub struct RouteRef {
    index: usize,
}

impl RouteRef {
    /// Names the route so URLs can be built with `route("posts.show", id)`. Group name prefixes are added in front.
    pub fn name(self, name: &str) -> Self {
        with_builder(|b| {
            let route = &mut b.routes[self.index];
            route.name = Some(format!("{}{name}", route.name_prefix));
        });
        self
    }

    pub fn middleware<M: Middleware>(self, m: M) -> Self {
        self.layer(Layer::new(m))
    }

    pub(crate) fn layer(self, layer: Layer) -> Self {
        with_builder(|b| b.routes[self.index].layers.push(layer));
        self
    }
}

fn action_name<H>() -> String {
    let full = std::any::type_name::<H>();
    let parts: Vec<&str> = full.split("::").collect();
    match parts.as_slice() {
        [.., module, func] if !func.contains('{') => format!("{module}::{func}"),
        _ => "closure".to_string(),
    }
}

macro_rules! method_fns {
    ($($fn_name:ident => $method:ident, $router:path;)*) => {$(
        pub fn $fn_name<H, T>(path: &str, handler: H) -> RouteRef
        where
            H: Handler<T, ()>,
            T: 'static,
        {
            add(vec![Method::$method], path, action_name::<H>(), $router(handler))
        }
    )*};
}

method_fns! {
    get => GET, routing::get;
    post => POST, routing::post;
    put => PUT, routing::put;
    patch => PATCH, routing::patch;
    delete => DELETE, routing::delete;
}

/// A route that answers every method.
pub fn any<H, T>(path: &str, handler: H) -> RouteRef
where
    H: Handler<T, ()>,
    T: 'static,
{
    add(Vec::new(), path, action_name::<H>(), routing::any(handler))
}

/// Sends `from` to `to` with a 302.
pub fn redirect(from: &str, to: &str) -> RouteRef {
    let to = to.to_string();
    let target = to.clone();
    let handler = routing::get(move || {
        let to = to.clone();
        async move { rustvel_http::response::redirect(to) }
    });
    add(vec![Method::GET], from, format!("redirect → {target}"), handler)
}

/// Starts a group of routes that share a path prefix, a name prefix or middleware.
#[must_use = "call .group(|| { ... }) to add routes to the group"]
#[derive(Default)]
pub struct GroupBuilder {
    group: Group,
}

impl GroupBuilder {
    pub fn prefix(mut self, prefix: &str) -> Self {
        self.group.prefix = join(&self.group.prefix, prefix);
        self
    }

    /// Names every route in the group with this prefix, such as `admin.`.
    pub fn name(mut self, prefix: &str) -> Self {
        self.group.name.push_str(prefix);
        self
    }

    pub fn middleware<M: Middleware>(mut self, m: M) -> Self {
        self.group.layers.push(Layer::new(m));
        self
    }

    pub fn group(self, routes: impl FnOnce()) {
        with_builder(|b| b.groups.push(self.group));
        routes();
        with_builder(|b| b.groups.pop());
    }
}

pub fn prefix(prefix: &str) -> GroupBuilder {
    GroupBuilder::default().prefix(prefix)
}

pub fn name(prefix: &str) -> GroupBuilder {
    GroupBuilder::default().name(prefix)
}

pub fn middleware<M: Middleware>(m: M) -> GroupBuilder {
    GroupBuilder::default().middleware(m)
}

pub(crate) fn controller_name<C>() -> String {
    short_name::<C>()
}

#[cfg(test)]
mod tests {
    use super::join;

    #[test]
    fn joins_paths() {
        assert_eq!(join("", "/"), "/");
        assert_eq!(join("/", ""), "/");
        assert_eq!(join("/admin/", "/users/"), "/admin/users");
        assert_eq!(join("api", "v1/{post}"), "/api/v1/{post}");
    }
}
