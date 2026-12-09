//! Routing on top of axum.

mod middleware;
mod resource;
pub mod route;
mod table;
pub mod url;

pub use axum::middleware::Next;
pub use middleware::Middleware;
pub use resource::{Controller, PendingResource};
pub use route::{collect, GroupBuilder, RouteRef};
pub use table::{RouteInfo, RouteTable};
