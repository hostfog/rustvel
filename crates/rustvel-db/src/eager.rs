//! Eager loading: a relation for a whole list in one query, instead of one query per row.
//!
//! ```ignore
//! let posts = Post::query().latest("id").get().await?;          // 1 query
//! let authors = posts.load_belongs_to::<User>("user_id").await?; // 1 query for every author
//! let comments = posts.load_has_many::<Comment>("post_id").await?;
//!
//! for post in &posts {
//!     let author = authors.get(post.user_id);                    // Option<&User>
//!     let count = comments.of(post.id).len();                    // &[Comment]
//! }
//! ```

use std::collections::HashMap;
use std::future::Future;

use serde_json::Value;

use crate::query::to_map;
use crate::value::{from_row, Row};
use crate::{Error, Model, Result};

/// Related models by the key they belong to.
#[derive(Debug, Clone)]
pub struct Related<R> {
    one: HashMap<i64, R>,
}

impl<R> Related<R> {
    pub fn get(&self, key: i64) -> Option<&R> {
        self.one.get(&key)
    }

    pub fn len(&self) -> usize {
        self.one.len()
    }

    pub fn is_empty(&self) -> bool {
        self.one.is_empty()
    }
}

/// Lists of related models by the key they belong to.
#[derive(Debug, Clone)]
pub struct RelatedMany<R> {
    many: HashMap<i64, Vec<R>>,
}

impl<R> RelatedMany<R> {
    /// The related models for one parent; empty when it has none.
    pub fn of(&self, key: i64) -> &[R] {
        self.many.get(&key).map(Vec::as_slice).unwrap_or_default()
    }

    pub fn into_map(self) -> HashMap<i64, Vec<R>> {
        self.many
    }
}

fn number(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

fn values<M: serde::Serialize>(items: &[M], field: &str) -> Vec<i64> {
    let mut out: Vec<i64> = items.iter().filter_map(|m| number(to_map(m).ok()?.get(field))).collect();
    out.sort_unstable();
    out.dedup();
    out
}

pub trait EagerLoad<M: Model> {
    /// The model each item points at through `foreign_key`, keyed by that id.
    fn load_belongs_to<R: Model>(&self, foreign_key: &str) -> impl Future<Output = Result<Related<R>>> + Send;

    /// The models pointing at each item through `foreign_key`, keyed by the item's id.
    fn load_has_many<R: Model>(&self, foreign_key: &str) -> impl Future<Output = Result<RelatedMany<R>>> + Send;

    /// Many-to-many through a pivot table, keyed by the item's id.
    fn load_many_to_many<R: Model>(
        &self,
        pivot: &str,
        foreign_key: &str,
        related_key: &str,
    ) -> impl Future<Output = Result<RelatedMany<R>>> + Send;
}

impl<M: Model> EagerLoad<M> for [M] {
    fn load_belongs_to<R: Model>(&self, foreign_key: &str) -> impl Future<Output = Result<Related<R>>> + Send {
        let ids = values(self, foreign_key);
        async move {
            if ids.is_empty() {
                return Ok(Related { one: HashMap::new() });
            }
            let found = R::query().where_in(&format!("{}.{}", R::TABLE, R::KEY), ids).get().await?;
            Ok(Related { one: found.into_iter().map(|r| (r.key(), r)).collect() })
        }
    }

    fn load_has_many<R: Model>(&self, foreign_key: &str) -> impl Future<Output = Result<RelatedMany<R>>> + Send {
        let keys: Vec<i64> = self.iter().map(Model::key).collect();
        let fk = foreign_key.to_string();
        async move {
            let mut many: HashMap<i64, Vec<R>> = HashMap::new();
            if keys.is_empty() {
                return Ok(RelatedMany { many });
            }
            for r in R::query().where_in(&fk, keys).get().await? {
                if let Some(parent) = number(to_map(&r)?.get(&fk)) {
                    many.entry(parent).or_default().push(r);
                }
            }
            Ok(RelatedMany { many })
        }
    }

    fn load_many_to_many<R: Model>(
        &self,
        pivot: &str,
        foreign_key: &str,
        related_key: &str,
    ) -> impl Future<Output = Result<RelatedMany<R>>> + Send {
        let keys: Vec<i64> = self.iter().map(Model::key).collect();
        let query = R::query()
            .select(&[&format!("{}.*", R::TABLE), &format!("{pivot}.{foreign_key} as rustvel_pivot_parent")])
            .join(pivot, &format!("{pivot}.{related_key}"), "=", &format!("{}.{}", R::TABLE, R::KEY))
            .where_in(&format!("{pivot}.{foreign_key}"), keys.clone())
            .cast::<Row>();
        async move {
            let mut many: HashMap<i64, Vec<R>> = HashMap::new();
            if keys.is_empty() {
                return Ok(RelatedMany { many });
            }
            for mut row in query.get().await? {
                let parent = number(row.get("rustvel_pivot_parent")).unwrap_or(0);
                row.remove("rustvel_pivot_parent");
                many.entry(parent).or_default().push(from_row(row).map_err(Error::from)?);
            }
            Ok(RelatedMany { many })
        }
    }
}
