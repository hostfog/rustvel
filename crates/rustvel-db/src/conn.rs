use std::future::Future;
use std::sync::{Arc, OnceLock};

use serde_json::Value;
use sqlx::any::{AnyPoolOptions, AnyQueryResult, AnyRow};
use sqlx::{Any, AnyPool, Executor, Transaction};
use tokio::sync::{Mutex, OnceCell};

use crate::grammar::Sql;
use crate::value::{bind_all, row_to_map, Row};
use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Driver {
    Sqlite,
    Postgres,
    MySql,
}

impl Driver {
    fn from_url(url: &str) -> Result<Self> {
        match url.split(':').next().unwrap_or("") {
            "sqlite" => Ok(Self::Sqlite),
            "postgres" | "postgresql" => Ok(Self::Postgres),
            "mysql" | "mariadb" => Ok(Self::MySql),
            other => Err(Error::Config(format!("unsupported database `{other}`: use sqlite, postgres or mysql"))),
        }
    }
}

static POOL: OnceCell<AnyPool> = OnceCell::const_new();
static DRIVER: OnceLock<Driver> = OnceLock::new();

type Tx = Arc<Mutex<Option<Transaction<'static, Any>>>>;

tokio::task_local! {
    static TX: Tx;
}

/// Connects to `url`. Without this, the first query connects using `database.url`.
pub async fn connect(url: &str) -> Result<()> {
    let url = url.to_string();
    POOL.get_or_try_init(|| open(url)).await?;
    Ok(())
}

/// The connection pool, connecting on first use.
pub async fn pool() -> Result<&'static AnyPool> {
    POOL.get_or_try_init(|| {
        let url: String = rustvel_core::config::get_or("database.url", "sqlite://database/database.sqlite".to_string());
        open(url)
    })
    .await
}

/// Which database is in use. Before the first connection this reads `database.url`.
pub fn driver() -> Driver {
    *DRIVER.get().unwrap_or(&{
        let url: String = rustvel_core::config::get_or("database.url", "sqlite:".to_string());
        Driver::from_url(&url).unwrap_or(Driver::Sqlite)
    })
}

async fn open(url: String) -> Result<AnyPool> {
    sqlx::any::install_default_drivers();
    let kind = Driver::from_url(&url)?;
    let _ = DRIVER.set(kind);
    let url = if kind == Driver::Sqlite { sqlite_url(&url)? } else { url };
    let memory = url.contains(":memory:");
    let max: u32 = rustvel_core::config::get_or("database.max_connections", 10);

    let mut options = AnyPoolOptions::new().max_connections(if memory { 1 } else { max });
    if memory {
        // An in-memory database lives as long as its one connection.
        options = options.min_connections(1).idle_timeout(None).max_lifetime(None);
    }
    if kind == Driver::Sqlite {
        options = options.after_connect(|conn, _| {
            Box::pin(async move {
                conn.execute("PRAGMA foreign_keys = ON").await?;
                Ok(())
            })
        });
    }
    Ok(options.connect(&url).await?)
}

/// Makes a relative SQLite path relative to the app, creates its folder and lets SQLite create the file.
fn sqlite_url(url: &str) -> Result<String> {
    let path = url.trim_start_matches("sqlite://").trim_start_matches("sqlite:");
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    if path.is_empty() || path.contains(":memory:") {
        return Ok("sqlite::memory:".into());
    }
    let full = if path.starts_with('/') { path.into() } else { rustvel_core::base_path().join(path) };
    if let Some(dir) = full.parent() {
        std::fs::create_dir_all(dir).map_err(|e| Error::Config(format!("{}: {e}", dir.display())))?;
    }
    let query = if query.is_empty() { "mode=rwc".to_string() } else { query.to_string() };
    Ok(format!("sqlite://{}?{query}", full.display()))
}

/// Runs `f` in a transaction: committed when it returns `Ok`, rolled back on `Err`. Every query inside, models
/// included, uses the transaction. A transaction inside another joins the outer one.
pub async fn transaction<F, Fut, T>(f: F) -> Result<T>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Result<T>>,
{
    if TX.try_with(|_| ()).is_ok() {
        return f().await;
    }
    let tx: Tx = Arc::new(Mutex::new(Some(pool().await?.begin().await?)));
    let result = TX.scope(tx.clone(), f()).await;
    let open = tx.lock().await.take();
    if let Some(open) = open {
        match &result {
            Ok(_) => open.commit().await?,
            Err(_) => open.rollback().await?,
        }
    }
    result
}

type QueryListener = fn(&str, &[Value], f64);

static LISTENERS: std::sync::RwLock<Vec<QueryListener>> = std::sync::RwLock::new(Vec::new());

/// Calls `f` after every query with the SQL, its values and how long it took in milliseconds. For logging and
/// the inspector.
pub fn listen(f: QueryListener) {
    LISTENERS.write().unwrap_or_else(|e| e.into_inner()).push(f);
}

fn ran(sql: &Sql, started: std::time::Instant) {
    let listeners = LISTENERS.read().unwrap_or_else(|e| e.into_inner());
    if !listeners.is_empty() {
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        listeners.iter().for_each(|f| f(&sql.text, &sql.binds, ms));
    }
}

pub(crate) async fn fetch(sql: Sql) -> Result<Vec<AnyRow>> {
    let started = std::time::Instant::now();
    let result = fetch_inner(&sql).await;
    ran(&sql, started);
    result
}

async fn fetch_inner(sql: &Sql) -> Result<Vec<AnyRow>> {
    tracing::debug!(sql = %sql.text, "query");
    let query = bind_all(sqlx::query(sqlx::AssertSqlSafe(sql.text.clone())), &sql.binds);
    match TX.try_with(Arc::clone) {
        Ok(tx) => {
            let mut guard = tx.lock().await;
            let conn = guard.as_mut().ok_or_else(|| Error::Config("the transaction has ended".into()))?;
            Ok(query.fetch_all(&mut **conn).await?)
        }
        Err(_) => Ok(query.fetch_all(pool().await?).await?),
    }
}

pub(crate) async fn run(sql: Sql) -> Result<AnyQueryResult> {
    let started = std::time::Instant::now();
    let result = run_inner(&sql).await;
    ran(&sql, started);
    result
}

async fn run_inner(sql: &Sql) -> Result<AnyQueryResult> {
    tracing::debug!(sql = %sql.text, "statement");
    let query = bind_all(sqlx::query(sqlx::AssertSqlSafe(sql.text.clone())), &sql.binds);
    match TX.try_with(Arc::clone) {
        Ok(tx) => {
            let mut guard = tx.lock().await;
            let conn = guard.as_mut().ok_or_else(|| Error::Config("the transaction has ended".into()))?;
            Ok(query.execute(&mut **conn).await?)
        }
        Err(_) => Ok(query.execute(pool().await?).await?),
    }
}

/// Runs a raw query. Write `?` for each value, on every database.
///
/// ```ignore
/// let rows = DB::select("SELECT * FROM users WHERE votes > ?", &[100.into()]).await?;
/// ```
pub async fn select(sql: &str, binds: &[Value]) -> Result<Vec<Row>> {
    let rows = fetch(Sql::raw(driver(), sql, binds)).await?;
    Ok(rows.iter().map(row_to_map).collect())
}

/// Runs a raw statement and returns the number of rows it changed.
pub async fn statement(sql: &str, binds: &[Value]) -> Result<u64> {
    Ok(run(Sql::raw(driver(), sql, binds)).await?.rows_affected())
}

/// Runs SQL with no values, several statements allowed (for schema scripts).
/// Inside `transaction` it runs on the transaction's connection, like every other query.
pub async fn execute_raw(sql: &str) -> Result<()> {
    let sql = sqlx::AssertSqlSafe(sql.to_string());
    match TX.try_with(Arc::clone) {
        Ok(tx) => {
            let mut guard = tx.lock().await;
            let conn = guard.as_mut().ok_or_else(|| Error::Config("the transaction has ended".into()))?;
            (&mut **conn).execute(sql).await?;
        }
        Err(_) => {
            pool().await?.execute(sql).await?;
        }
    }
    Ok(())
}
