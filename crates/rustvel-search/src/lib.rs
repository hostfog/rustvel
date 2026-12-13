//! Full-text search for models.
//!
//! `config/search.toml`:
//!
//! ```toml
//! driver = "${SEARCH_DRIVER:database}"   # database (LIKE queries, nothing to run), meilisearch, algolia or typesense
//! prefix = ""                           # put before index names, to share one Meilisearch
//!
//! [meilisearch]
//! host = "${MEILISEARCH_HOST:http://127.0.0.1:7700}"
//! key = "${MEILISEARCH_KEY:}"
//!
//! [algolia]
//! id = "${ALGOLIA_APP_ID:}"
//! secret = "${ALGOLIA_SECRET:}"
//!
//! [typesense]
//! host = "${TYPESENSE_HOST:http://127.0.0.1:8108}"
//! key = "${TYPESENSE_API_KEY:}"
//! ```
//!
//! ```ignore
//! impl Searchable for Post {
//!     fn searchable_columns() -> &'static [&'static str] { &["title", "body"] }
//!     fn filterable() -> &'static [&'static str] { &["user_id"] }
//! }
//!
//! let posts = search::search::<Post>("rust axum").where_("user_id", 7).paginate(15, page).await?;
//!
//! // keep the index up to date: in the model's events, or after saving
//! search::index(&post).await?;
//! search::remove(&post).await?;
//! search::import::<Post>().await?;     // everything, in chunks; `search:import` does this for registered models
//! ```
//!
//! The database driver needs no indexing at all: it searches the table itself.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

mod engines;

use rustvel_db::{Error, Model, Page, Result};
use serde::Serialize;
use serde_json::Value;

pub trait Searchable: Model {
    /// The columns the database driver searches, and what Meilisearch gets by default.
    fn searchable_columns() -> &'static [&'static str];

    /// Columns [`Search::where_`] may filter on.
    fn filterable() -> &'static [&'static str] {
        &[]
    }

    /// The document sent to the search engine. Defaults to the key and the searchable columns.
    fn to_searchable(&self) -> Value {
        let row = serde_json::to_value(self).unwrap_or_default();
        let mut doc = serde_json::Map::new();
        doc.insert(Self::KEY.to_string(), row[Self::KEY].clone());
        for column in Self::searchable_columns().iter().chain(Self::filterable()) {
            doc.insert(column.to_string(), row[*column].clone());
        }
        Value::Object(doc)
    }

    /// The index name: the table, with `search.prefix` in front.
    fn search_index() -> String {
        format!("{}{}", rustvel_core::config::get_or("search.prefix", String::new()), Self::TABLE)
    }

    /// Whether this row belongs in the index at all (drafts might not).
    fn should_be_searchable(&self) -> bool {
        true
    }
}

fn driver() -> String {
    rustvel_core::config::get_or("search.driver", "database".to_string())
}

/// The engine, or `None` for the database driver (which needs no index).
fn engine() -> Option<String> {
    Some(driver()).filter(|d| matches!(d.as_str(), "meilisearch" | "algolia" | "typesense"))
}

/// Adds or updates one model in the index. Removes it when `should_be_searchable` says no.
pub async fn index<M: Searchable>(model: &M) -> Result<()> {
    if !model.should_be_searchable() {
        return remove(model).await;
    }
    if let Some(engine) = engine() {
        engines::put(&engine, &M::search_index(), M::KEY, vec![model.to_searchable()]).await?;
    }
    Ok(())
}

pub async fn remove<M: Searchable>(model: &M) -> Result<()> {
    if let Some(engine) = engine() {
        engines::delete(&engine, &M::search_index(), model.key()).await?;
    }
    Ok(())
}

/// Sends every row to the index, 500 at a time. Returns how many went.
pub async fn import<M: Searchable>() -> Result<u64> {
    let Some(engine) = engine() else { return Ok(0) };
    engines::prepare(&engine, &M::search_index(), M::filterable()).await?;
    let mut done = 0;
    let mut page = 1;
    loop {
        let rows: Vec<M> = M::query().oldest(M::KEY).for_page(page, 500).get().await?;
        if rows.is_empty() {
            return Ok(done);
        }
        let docs: Vec<Value> =
            rows.iter().filter(|m| m.should_be_searchable()).map(Searchable::to_searchable).collect();
        done += docs.len() as u64;
        engines::put(&engine, &M::search_index(), M::KEY, docs).await?;
        page += 1;
    }
}

/// Empties the model's index.
pub async fn flush<M: Searchable>() -> Result<()> {
    if let Some(engine) = engine() {
        engines::flush(&engine, &M::search_index()).await?;
    }
    Ok(())
}

/// Starts a search.
pub fn search<M: Searchable>(query: &str) -> Search<M> {
    Search { query: query.to_string(), filters: Vec::new(), _model: std::marker::PhantomData }
}

pub struct Search<M> {
    query: String,
    filters: Vec<(String, Value)>,
    _model: std::marker::PhantomData<fn() -> M>,
}

impl<M: Searchable> Search<M> {
    /// Only results where `column` equals `value`. The column must be in `filterable()`.
    pub fn where_(mut self, column: &str, value: impl Serialize) -> Self {
        self.filters.push((column.to_string(), serde_json::to_value(value).unwrap_or_default()));
        self
    }

    pub async fn get(self) -> Result<Vec<M>> {
        Ok(self.run(1000, 0).await?.0)
    }

    pub async fn first(self) -> Result<Option<M>> {
        Ok(self.run(1, 0).await?.0.into_iter().next())
    }

    pub async fn paginate(self, per_page: u64, page: u64) -> Result<Page<M>> {
        let page = page.max(1);
        let (data, total) = self.run(per_page, (page - 1) * per_page).await?;
        Ok(Page::new(data, total, per_page.max(1), page))
    }

    async fn run(self, limit: u64, offset: u64) -> Result<(Vec<M>, u64)> {
        for (column, _) in &self.filters {
            if !M::filterable().contains(&column.as_str()) {
                return Err(Error::Config(format!("`{column}` isn't in {}::filterable()", std::any::type_name::<M>())));
            }
        }
        if let Some(engine) = engine() {
            return self.run_engine(&engine, limit, offset).await;
        }
        let words: Vec<String> =
            self.query.split_whitespace().map(|w| format!("%{}%", w.replace(['%', '_'], ""))).collect();
        let build = || {
            let mut query = M::query();
            for (column, value) in &self.filters {
                query = query.where_(column, value.clone());
            }
            // Every word has to appear in at least one column.
            for word in &words {
                query = query.where_group(|mut q| {
                    for (i, column) in M::searchable_columns().iter().enumerate() {
                        q = if i == 0 { q.where_op(column, "like", word) } else { q.or_where_op(column, "like", word) };
                    }
                    q
                });
            }
            query
        };
        let total = build().count().await? as u64;
        let data = build().oldest(M::KEY).limit(limit).offset(offset).get().await?;
        Ok((data, total))
    }

    async fn run_engine(self, engine: &str, limit: u64, offset: u64) -> Result<(Vec<M>, u64)> {
        let query = engines::Query {
            index: M::search_index(),
            key: M::KEY,
            text: &self.query,
            filters: &self.filters,
            columns: M::searchable_columns(),
            limit,
            offset,
        };
        let (ids, total) = engines::search(engine, query).await?;
        let mut found: HashMap<i64, M> = M::find_many(ids.clone()).await?.into_iter().map(|m| (m.key(), m)).collect();
        // The engine's order is the relevance order: keep it.
        Ok((ids.iter().filter_map(|id| found.remove(id)).collect(), total))
    }
}

type Importer = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Result<u64>> + Send>> + Send + Sync>;

static REGISTERED: RwLock<Vec<(String, Importer)>> = RwLock::new(Vec::new());

/// Lets `search:import <table>` import this model. Call at boot.
pub fn register<M: Searchable>() {
    let importer: Importer = Arc::new(|| Box::pin(import::<M>()));
    REGISTERED.write().unwrap_or_else(|e| e.into_inner()).push((M::TABLE.to_string(), importer));
}

/// Imports the registered models, or only the one whose table is `only`. Returns `(table, rows)` for each.
pub async fn import_registered(only: Option<&str>) -> Result<Vec<(String, u64)>> {
    let all: Vec<(String, Importer)> = REGISTERED.read().unwrap_or_else(|e| e.into_inner()).clone();
    let mut out = Vec::new();
    for (table, run) in all {
        if only.is_none_or(|o| o == table) {
            out.push((table, run().await?));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
