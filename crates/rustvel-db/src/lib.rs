//! The database: one connection pool, a query builder, models and migrations.
//!
//! `config/database.toml`:
//!
//! ```toml
//! url = "${DATABASE_URL:sqlite://database/database.sqlite}"
//! max_connections = 10
//! ```
//!
//! SQLite, Postgres (`postgres://user:pass@host/db`) and MySQL (`mysql://user:pass@host/db`) are supported.
//!
//! ```ignore
//! let users = DB::table("users").where_("active", true).order_by("name", "asc").get().await?;
//! let posts = Post::query().where_op("votes", ">", 10).latest("id").paginate(15, page).await?;
//! ```

mod conn;
mod eager;
mod error;
mod factory;
mod grammar;
pub mod migrate;
mod model;
mod query;
pub mod schema;
mod value;

pub mod casts;

pub use conn::{connect, driver, execute_raw, listen, pool, select, statement, transaction, Driver};
pub use eager::{EagerLoad, Related, RelatedMany};
pub use error::{Error, Result};
pub use factory::{factory, Builder as FactoryBuilder, Factory};
pub use migrate::Migration;
pub use model::{Events, Model, Page};
pub use query::{CursorPage, Query};
pub use schema::{Blueprint, Schema};
pub use value::{from_row, Row};

/// Starts a query on a table.
pub fn table(name: &str) -> Query<Row> {
    Query::new(name)
}

/// The same, written as `DB::table("users")`.
#[allow(non_snake_case)]
pub mod DB {
    pub use super::{select, statement, table, transaction};
}

#[cfg(test)]
mod tests;
