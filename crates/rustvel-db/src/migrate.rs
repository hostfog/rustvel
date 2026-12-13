//! Migrations: numbered changes to the schema, run in order and recorded in a `migrations` table.
//!
//! ```ignore
//! pub struct CreatePostsTable;
//!
//! impl Migration for CreatePostsTable {
//!     fn name(&self) -> &'static str { "2026_11_30_000001_create_posts_table" }
//!     fn up(&self, s: &mut Schema) { s.create("posts", |t| { t.id(); t.string("title", 120); t.timestamps(); }); }
//!     fn down(&self, s: &mut Schema) { s.drop_if_exists("posts"); }
//! }
//! ```

use sqlx::Executor;

use crate::conn::{driver, pool};
use crate::{statement, table, Driver, Result, Schema};

pub trait Migration: Send + Sync {
    /// Unique and sortable: `2026_11_30_000001_create_posts_table`.
    fn name(&self) -> &'static str;
    fn up(&self, schema: &mut Schema);
    fn down(&self, schema: &mut Schema);
}

async fn ensure_table() -> Result<()> {
    let mut s = Schema::new(driver());
    let exists = has_table("migrations").await?;
    if !exists {
        s.create("migrations", |t| {
            t.id();
            t.string("migration", 255);
            t.integer("batch");
        });
        for sql in s.statements {
            statement(&sql, &[]).await?;
        }
    }
    Ok(())
}

/// Whether a table exists.
pub async fn has_table(name: &str) -> Result<bool> {
    let (sql, bind) = match driver() {
        Driver::Sqlite => ("SELECT name FROM sqlite_master WHERE type = 'table' AND name = ?", name),
        Driver::Postgres => (
            "SELECT CAST(tablename AS TEXT) AS t FROM pg_tables WHERE schemaname = current_schema() AND tablename = ?",
            name,
        ),
        Driver::MySql => (
            "SELECT table_name FROM information_schema.tables WHERE table_schema = DATABASE() AND table_name = ?",
            name,
        ),
    };
    Ok(!crate::select(sql, &[bind.into()]).await?.is_empty())
}

async fn ran() -> Result<Vec<(String, i64)>> {
    let rows = table("migrations").order_by("id", "asc").get().await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| Some((r.get("migration")?.as_str()?.to_string(), r.get("batch")?.as_i64()?)))
        .collect())
}

async fn apply(sql: Vec<String>) -> Result<()> {
    for statement_sql in sql {
        statement(&statement_sql, &[]).await?;
    }
    Ok(())
}

/// Runs every migration not run yet, as one new batch. Returns their names.
pub async fn run(migrations: &[Box<dyn Migration>]) -> Result<Vec<String>> {
    ensure_table().await?;
    let done = ran().await?;
    let batch = done.iter().map(|(_, b)| *b).max().unwrap_or(0) + 1;
    let mut pending: Vec<&Box<dyn Migration>> =
        migrations.iter().filter(|m| !done.iter().any(|(name, _)| name == m.name())).collect();
    pending.sort_by_key(|m| m.name());

    let mut names = Vec::new();
    for m in pending {
        let mut schema = Schema::new(driver());
        m.up(&mut schema);
        apply(schema.statements).await?;
        table("migrations").insert(serde_json::json!({ "migration": m.name(), "batch": batch })).await?;
        names.push(m.name().to_string());
    }
    Ok(names)
}

/// Undoes the last `steps` batches. Returns the names rolled back.
pub async fn rollback(migrations: &[Box<dyn Migration>], steps: usize) -> Result<Vec<String>> {
    ensure_table().await?;
    let done = ran().await?;
    let mut batches: Vec<i64> = done.iter().map(|(_, b)| *b).collect();
    batches.sort_unstable();
    batches.dedup();
    let undo: Vec<i64> = batches.into_iter().rev().take(steps.max(1)).collect();
    let mut names = Vec::new();
    for (name, _) in done.iter().rev().filter(|(_, b)| undo.contains(b)) {
        let Some(m) = migrations.iter().find(|m| m.name() == name) else {
            tracing::warn!("migration {name} was run but isn't in the app any more; skipping it");
            continue;
        };
        let mut schema = Schema::new(driver());
        m.down(&mut schema);
        apply(schema.statements).await?;
        table("migrations").where_("migration", name.as_str()).delete().await?;
        names.push(name.clone());
    }
    Ok(names)
}

/// Undoes every migration.
pub async fn reset(migrations: &[Box<dyn Migration>]) -> Result<Vec<String>> {
    rollback(migrations, usize::MAX).await
}

/// Drops every table, then runs all migrations.
pub async fn fresh(migrations: &[Box<dyn Migration>]) -> Result<Vec<String>> {
    drop_all_tables().await?;
    run(migrations).await
}

/// Each migration's name and the batch it ran in, or `None` if pending.
pub async fn status(migrations: &[Box<dyn Migration>]) -> Result<Vec<(String, Option<i64>)>> {
    ensure_table().await?;
    let done = ran().await?;
    let mut names: Vec<&str> = migrations.iter().map(|m| m.name()).collect();
    names.sort_unstable();
    Ok(names.into_iter().map(|n| (n.to_string(), done.iter().find(|(d, _)| d == n).map(|(_, b)| *b))).collect())
}

pub async fn drop_all_tables() -> Result<()> {
    let driver = driver();
    let list = match driver {
        Driver::Sqlite => "SELECT name AS t FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
        Driver::Postgres => "SELECT CAST(tablename AS TEXT) AS t FROM pg_tables WHERE schemaname = current_schema()",
        Driver::MySql => "SELECT table_name AS t FROM information_schema.tables WHERE table_schema = DATABASE()",
    };
    let names: Vec<String> = crate::select(list, &[])
        .await?
        .into_iter()
        .filter_map(|r| r.get("t").and_then(|v| v.as_str()).map(str::to_string))
        .collect();

    // One connection throughout, since the foreign-key switch is per connection.
    let mut conn = pool().await?.acquire().await?;
    let (off, on) = match driver {
        Driver::Sqlite => ("PRAGMA foreign_keys = OFF", "PRAGMA foreign_keys = ON"),
        Driver::MySql => ("SET FOREIGN_KEY_CHECKS = 0", "SET FOREIGN_KEY_CHECKS = 1"),
        Driver::Postgres => ("", ""),
    };
    if !off.is_empty() {
        conn.execute(off).await?;
    }
    for name in names {
        let cascade = if driver == Driver::Postgres { " CASCADE" } else { "" };
        conn.execute(sqlx::AssertSqlSafe(format!(
            "DROP TABLE IF EXISTS {}{cascade}",
            crate::grammar::quote(driver, &name)
        )))
        .await?;
    }
    if !on.is_empty() {
        conn.execute(on).await?;
    }
    Ok(())
}
