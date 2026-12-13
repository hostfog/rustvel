//! Models: a struct per table.
//!
//! ```ignore
//! #[derive(Model, Serialize, Deserialize)]
//! pub struct Post {
//!     pub id: i64,
//!     pub user_id: i64,
//!     pub title: String,
//!     pub created_at: Option<String>,
//!     pub updated_at: Option<String>,
//! }
//!
//! let post = Post::create(json!({"user_id": 1, "title": "Hello"})).await?;
//! let mine = Post::query().where_("user_id", 1).latest("id").get().await?;
//! let author: User = post.belongs_to::<User>("user_id").first_or_fail().await?;
//! ```

use std::future::Future;

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::query::to_map;
use crate::value::from_row;
use crate::{Error, Query, Result};

/// Hooks around saving and deleting. `#[derive(Model)]` writes an empty one; with
/// `#[model(events)]` you write your own:
///
/// ```ignore
/// #[derive(Model, Serialize, Deserialize)]
/// #[model(events)]
/// pub struct Post { pub id: i64, pub title: String, pub slug: String }
///
/// impl Events for Post {
///     fn creating(attributes: &mut Map<String, Value>) {
///         let title = attributes["title"].as_str().unwrap_or_default().to_lowercase();
///         attributes.insert("slug".into(), title.replace(' ', "-").into());
///     }
///     async fn deleted(&self) -> Result<()> {
///         cache::forget(&format!("post:{}", self.id)).await;
///         Ok(())
///     }
/// }
/// ```
pub trait Events: Sized + Send + Sync {
    /// Before a new row is inserted: change or add values.
    fn creating(_attributes: &mut Map<String, Value>) {}

    /// Before an existing row is updated.
    fn updating(_attributes: &mut Map<String, Value>) {}

    fn created(&self) -> impl Future<Output = Result<()>> + Send {
        async { Ok(()) }
    }

    fn updated(&self) -> impl Future<Output = Result<()>> + Send {
        async { Ok(()) }
    }

    fn deleted(&self) -> impl Future<Output = Result<()>> + Send {
        async { Ok(()) }
    }
}

/// A table's row type. `#[derive(Model)]` writes the constants and `key`; everything else comes free.
///
/// The table is the struct's name in snake case, plural (`BlogPost` → `blog_posts`), unless
/// `#[model(table = "...")]` says otherwise. `created_at` and `updated_at` are filled in when the struct has them.
pub trait Model: Events + Serialize + DeserializeOwned + Send + Sync + Unpin + 'static {
    const TABLE: &'static str;
    const KEY: &'static str = "id";
    const TIMESTAMPS: bool = false;
    /// Deleting sets `deleted_at` instead of removing the row, and queries leave such rows out.
    const SOFT_DELETES: bool = false;
    /// Fields left out of [`Model::public`]: `#[model(hidden = "password, remember_token")]`.
    const HIDDEN: &'static [&'static str] = &[];

    /// The primary key; 0 for a model not yet saved.
    fn key(&self) -> i64;

    fn query() -> Query<Self> {
        let query = Query::new(Self::TABLE);
        if Self::SOFT_DELETES {
            query.without_deleted("deleted_at")
        } else {
            query
        }
    }

    /// The model as JSON without its hidden fields, for API responses.
    fn public(&self) -> Value {
        let mut map = to_map(self).unwrap_or_default();
        for field in Self::HIDDEN {
            map.remove(*field);
        }
        map.extend(self.appends());
        Value::Object(map)
    }

    /// Extra values for [`Model::public`], worked out from the fields.
    /// `#[model(appends = "full_name")]` calls the method `full_name(&self)` and adds what it returns.
    fn appends(&self) -> Map<String, Value> {
        Map::new()
    }

    /// `Post::where_("published", true)`: a query starting with one condition.
    fn where_(column: &str, value: impl Serialize) -> Query<Self> {
        Self::query().where_(column, value)
    }

    fn first_where(column: &str, value: impl Serialize + Send) -> impl Future<Output = Result<Option<Self>>> + Send {
        let query = Self::query().where_(column, value);
        async move { query.first().await }
    }

    fn find_many(ids: Vec<i64>) -> impl Future<Output = Result<Vec<Self>>> + Send {
        async move { Self::query().where_in(&key_column::<Self>(), ids).get().await }
    }

    fn count() -> impl Future<Output = Result<i64>> + Send {
        async { Self::query().count().await }
    }

    /// Every row, soft-deleted ones included.
    fn with_trashed() -> Query<Self> {
        Self::query().with_trashed()
    }

    /// Only soft-deleted rows.
    fn only_trashed() -> Query<Self> {
        Self::query().only_trashed()
    }

    fn all() -> impl Future<Output = Result<Vec<Self>>> + Send {
        async { Self::query().get().await }
    }

    fn find(id: i64) -> impl Future<Output = Result<Option<Self>>> + Send {
        async move { Self::query().where_(&key_column::<Self>(), id).first().await }
    }

    /// The model, or a not-found error that becomes a 404 response.
    fn find_or_fail(id: i64) -> impl Future<Output = Result<Self>> + Send {
        async move {
            Self::find(id)
                .await?
                .ok_or_else(|| Error::NotFound(rustvel_core::NotFound(format!("{} {id}", Self::TABLE))))
        }
    }

    /// Inserts a row from `attributes` (a struct or `json!({...})`) and returns the saved model.
    fn create(attributes: impl Serialize + Send) -> impl Future<Output = Result<Self>> + Send {
        let attributes = to_map(attributes);
        async move {
            let mut row = attributes?;
            row.remove(Self::KEY);
            Self::creating(&mut row);
            stamp::<Self>(&mut row, true);
            let id = Self::query().insert_get_id(row).await?;
            let model = Self::find_or_fail(id).await?;
            model.created().await?;
            Ok(model)
        }
    }

    /// Finds the first row matching `attributes`, or creates it.
    fn first_or_create(attributes: impl Serialize + Send) -> impl Future<Output = Result<Self>> + Send {
        let attributes = to_map(attributes);
        async move {
            let attributes = attributes?;
            let mut query = Self::query();
            for (k, v) in &attributes {
                query = query.where_(k, v);
            }
            match query.first().await? {
                Some(found) => Ok(found),
                None => Self::create(attributes).await,
            }
        }
    }

    /// Inserts the model if it's new (key 0), otherwise updates its row. Timestamps are set, and the model is
    /// reloaded so it holds what the database stored.
    fn save(&mut self) -> impl Future<Output = Result<()>> + Send {
        async move {
            let mut row = to_map(&*self)?;
            row.remove(Self::KEY);
            let new = self.key() == 0;
            if new {
                Self::creating(&mut row);
            } else {
                Self::updating(&mut row);
            }
            stamp::<Self>(&mut row, new);
            let id = if new {
                Self::query().insert_get_id(row).await?
            } else {
                row.remove("created_at");
                Self::with_trashed().where_(Self::KEY, self.key()).update(row).await?;
                self.key()
            };
            *self = Self::with_trashed()
                .where_(&key_column::<Self>(), id)
                .first()
                .await?
                .ok_or_else(|| Error::NotFound(rustvel_core::NotFound(format!("{} {id}", Self::TABLE))))?;
            if new {
                self.created().await
            } else {
                self.updated().await
            }
        }
    }

    /// Changes some fields and saves: `post.update(json!({"title": "New"})).await?`.
    fn update(&mut self, attributes: impl Serialize + Send) -> impl Future<Output = Result<()>> + Send {
        let changes = to_map(attributes);
        async move {
            let mut row = to_map(&*self)?;
            row.extend(changes?);
            *self = from_row(row)?;
            self.save().await
        }
    }

    /// Deletes the row, or with soft deletes, marks it deleted.
    fn delete(&self) -> impl Future<Output = Result<u64>> + Send {
        let key = self.key();
        async move {
            let query = Self::query().where_(Self::KEY, key);
            let count = if Self::SOFT_DELETES {
                query.update(serde_json::json!({ "deleted_at": rustvel_core::time::now() })).await?
            } else {
                query.delete().await?
            };
            if count > 0 {
                self.deleted().await?;
            }
            Ok(count)
        }
    }

    /// Removes the row for good, soft deletes or not.
    fn force_delete(&self) -> impl Future<Output = Result<u64>> + Send {
        let key = self.key();
        async move { Self::with_trashed().where_(Self::KEY, key).delete().await }
    }

    /// Brings back a soft-deleted model.
    fn restore(&mut self) -> impl Future<Output = Result<()>> + Send {
        async move {
            Self::with_trashed()
                .where_(Self::KEY, self.key())
                .update(serde_json::json!({ "deleted_at": Value::Null }))
                .await?;
            self.refresh().await
        }
    }

    /// Whether this model is soft-deleted.
    fn trashed(&self) -> bool {
        to_map(self).ok().and_then(|m| m.get("deleted_at").cloned()).is_some_and(|v| !v.is_null())
    }

    /// Deletes rows by key (soft-deletes them, for soft-deleting models).
    fn destroy(ids: Vec<i64>) -> impl Future<Output = Result<u64>> + Send {
        async move {
            let query = Self::query().where_in(Self::KEY, ids);
            if Self::SOFT_DELETES {
                query.update(serde_json::json!({ "deleted_at": rustvel_core::time::now() })).await
            } else {
                query.delete().await
            }
        }
    }

    /// Reloads the model from its row (soft-deleted or not).
    fn refresh(&mut self) -> impl Future<Output = Result<()>> + Send {
        async move {
            let key = self.key();
            *self = Self::with_trashed()
                .where_(&key_column::<Self>(), key)
                .first()
                .await?
                .ok_or_else(|| Error::NotFound(rustvel_core::NotFound(format!("{} {key}", Self::TABLE))))?;
            Ok(())
        }
    }

    /// The model this one points at: `post.belongs_to::<User>("user_id")`.
    fn belongs_to<R: Model>(&self, foreign_key: &str) -> Query<R> {
        let value = to_map(self).ok().and_then(|m| m.get(foreign_key).cloned()).unwrap_or(Value::Null);
        R::query().where_(&key_column::<R>(), value)
    }

    /// The models pointing at this one: `user.has_many::<Post>("user_id")`.
    fn has_many<R: Model>(&self, foreign_key: &str) -> Query<R> {
        R::query().where_(foreign_key, self.key())
    }

    /// Like `has_many`, for one: call `.first()` on it.
    fn has_one<R: Model>(&self, foreign_key: &str) -> Query<R> {
        self.has_many(foreign_key).limit(1)
    }

    /// Polymorphic: rows of `R` that point at this model through `<name>_type` and `<name>_id`. `comment.commentable_type` holds the parent's table name (`posts`, `videos`).
    fn morph_many<R: Model>(&self, name: &str) -> Query<R> {
        R::query().where_(&format!("{name}_type"), Self::TABLE).where_(&format!("{name}_id"), self.key())
    }

    /// Many-to-many through a pivot table: `post.belongs_to_many::<Tag>("post_tag", "post_id", "tag_id")`.
    fn belongs_to_many<R: Model>(&self, pivot: &str, foreign_key: &str, related_key: &str) -> Query<R> {
        R::query()
            .select(&[&format!("{}.*", R::TABLE)])
            .join(pivot, &format!("{pivot}.{related_key}"), "=", &key_column::<R>())
            .where_(&format!("{pivot}.{foreign_key}"), self.key())
    }

    /// Links this model to others in a pivot table, skipping links that already exist.
    fn attach(
        &self,
        pivot: &str,
        foreign_key: &str,
        related_key: &str,
        ids: Vec<i64>,
    ) -> impl Future<Output = Result<()>> + Send {
        let (pivot, fk, rk, key) = (pivot.to_string(), foreign_key.to_string(), related_key.to_string(), self.key());
        async move {
            for id in ids {
                let link = crate::table(&pivot).where_(&fk, key).where_(&rk, id);
                if !link.exists().await? {
                    let mut row = Map::new();
                    row.insert(fk.clone(), key.into());
                    row.insert(rk.clone(), id.into());
                    crate::table(&pivot).insert(row).await?;
                }
            }
            Ok(())
        }
    }

    fn detach(
        &self,
        pivot: &str,
        foreign_key: &str,
        related_key: &str,
        ids: Vec<i64>,
    ) -> impl Future<Output = Result<u64>> + Send {
        let query = crate::table(pivot).where_(foreign_key, self.key()).where_in(related_key, ids);
        async move { query.delete().await }
    }
}

fn key_column<M: Model>() -> String {
    format!("{}.{}", M::TABLE, M::KEY)
}

fn stamp<M: Model>(row: &mut Map<String, Value>, created: bool) {
    if M::TIMESTAMPS {
        let now = Value::String(rustvel_core::time::now());
        if created && row.get("created_at").is_none_or(Value::is_null) {
            row.insert("created_at".into(), now.clone());
        }
        row.insert("updated_at".into(), now);
    }
}

/// One page of results, ready to send as JSON.
#[derive(Debug, Clone, Serialize)]
pub struct Page<T> {
    pub data: Vec<T>,
    pub total: u64,
    pub per_page: u64,
    pub current_page: u64,
    pub last_page: u64,
    /// The first and last item's position on this page (1-based), or `None` on an empty page.
    pub from: Option<u64>,
    pub to: Option<u64>,
}

impl<T> Page<T> {
    pub fn new(data: Vec<T>, total: u64, per_page: u64, current_page: u64) -> Self {
        let last_page = total.div_ceil(per_page.max(1)).max(1);
        let from = (!data.is_empty()).then(|| current_page.saturating_sub(1).saturating_mul(per_page) + 1);
        let to = from.map(|f| f + data.len() as u64 - 1);
        Self { data, total, per_page, current_page, last_page, from, to }
    }

    pub fn has_more_pages(&self) -> bool {
        self.current_page < self.last_page
    }
}
