use std::collections::HashMap;

use axum::Router;

use crate::route::Route;

/// The routes an app registered, ready to become an axum [`Router`].
pub struct RouteTable {
    routes: Vec<Route>,
}

/// One row of `route:list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteInfo {
    pub methods: String,
    pub path: String,
    pub name: Option<String>,
    pub action: String,
    pub middleware: Vec<String>,
}

impl RouteTable {
    pub(crate) fn new(routes: Vec<Route>) -> Self {
        Self { routes }
    }

    pub fn len(&self) -> usize {
        self.routes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.routes.is_empty()
    }

    /// Route name → path, such as `posts.show` → `/posts/{post}`.
    pub fn names(&self) -> HashMap<String, String> {
        self.routes.iter().filter_map(|r| Some((r.name.clone()?, r.path.clone()))).collect()
    }

    /// The routes sorted by path, for `route:list`.
    pub fn list(&self) -> Vec<RouteInfo> {
        let mut rows: Vec<RouteInfo> = self
            .routes
            .iter()
            .map(|r| RouteInfo {
                methods: if r.methods.is_empty() {
                    "ANY".to_string()
                } else {
                    r.methods.iter().map(|m| m.as_str()).collect::<Vec<_>>().join("|")
                },
                path: r.path.clone(),
                name: r.name.clone(),
                action: r.action.clone(),
                middleware: r.layers.iter().map(|l| l.name.clone()).collect(),
            })
            .collect();
        rows.sort_by(|a, b| a.path.cmp(&b.path).then(a.methods.cmp(&b.methods)));
        rows
    }

    /// Builds the router. Middleware wraps in the order it was given: the outer group's runs first.
    ///
    /// Panics when two routes share a path and method, or two routes share a name, as both are mistakes in the
    /// routes file that should stop the app before it serves anything.
    pub fn into_router(self) -> Router {
        let mut seen = HashMap::new();
        for route in &self.routes {
            if let Some(name) = &route.name {
                if let Some(other) = seen.insert(name.clone(), route.path.clone()) {
                    panic!("route name `{name}` is used twice: {other} and {}", route.path);
                }
            }
        }
        self.routes.into_iter().fold(Router::new(), |router, route| {
            let handler = route.layers.iter().rev().fold(route.handler, |h, layer| layer.apply(h));
            router.route(&route.path, handler)
        })
    }
}
