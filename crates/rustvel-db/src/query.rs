//! The query builder.

use std::marker::PhantomData;

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{Map, Value};
use sqlx::Row as _;

use crate::conn::{self, driver};
use crate::grammar::{check_operator, Sql};
use crate::model::Page;
use crate::value::{from_row, row_to_map, Row};
use crate::{Driver, Error, Result};

#[derive(Debug, Clone)]
enum Where {
    Basic { or: bool, column: String, op: String, value: Value },
    In { or: bool, column: String, values: Vec<Value>, not: bool },
    Null { or: bool, column: String, not: bool },
    Between { or: bool, column: String, low: Value, high: Value },
    Column { or: bool, first: String, op: String, second: String },
    Raw { or: bool, sql: String, binds: Vec<Value> },
    Group { or: bool, wheres: Vec<Where> },
    InQuery { or: bool, column: String, query: Box<Query<Row>>, not: bool },
    Exists { or: bool, query: Box<Query<Row>>, not: bool },
}

impl Where {
    fn is_or(&self) -> bool {
        match self {
            Self::Basic { or, .. }
            | Self::In { or, .. }
            | Self::Null { or, .. }
            | Self::Between { or, .. }
            | Self::Column { or, .. }
            | Self::Raw { or, .. }
            | Self::Group { or, .. }
            | Self::InQuery { or, .. }
            | Self::Exists { or, .. } => *or,
        }
    }
}

#[derive(Debug, Clone)]
struct Join {
    kind: &'static str,
    table: String,
    first: String,
    op: String,
    second: String,
}

/// A query on one table. `T` is what rows are read into: a [`Row`] map, or a model.
#[derive(Debug)]
pub struct Query<T = Row> {
    table: String,
    columns: Vec<String>,
    distinct: bool,
    joins: Vec<Join>,
    wheres: Vec<Where>,
    groups: Vec<String>,
    havings: Vec<Where>,
    orders: Vec<(String, &'static str)>,
    limit: Option<u64>,
    offset: Option<u64>,
    unions: Vec<(Query<Row>, bool)>,
    lock: bool,
    /// The soft-delete column: rows with it set are left out.
    soft: Option<String>,
    /// Flips `soft` round: only the rows with it set.
    trashed_only: bool,
    _row: PhantomData<fn() -> T>,
}

impl<T> Clone for Query<T> {
    fn clone(&self) -> Self {
        Self {
            table: self.table.clone(),
            columns: self.columns.clone(),
            distinct: self.distinct,
            joins: self.joins.clone(),
            wheres: self.wheres.clone(),
            groups: self.groups.clone(),
            havings: self.havings.clone(),
            orders: self.orders.clone(),
            limit: self.limit,
            offset: self.offset,
            unions: self.unions.clone(),
            lock: self.lock,
            soft: self.soft.clone(),
            trashed_only: self.trashed_only,
            _row: PhantomData,
        }
    }
}

impl<T: DeserializeOwned> Query<T> {
    pub fn new(table: &str) -> Self {
        Self {
            table: table.to_string(),
            columns: Vec::new(),
            distinct: false,
            joins: Vec::new(),
            wheres: Vec::new(),
            groups: Vec::new(),
            havings: Vec::new(),
            orders: Vec::new(),
            limit: None,
            offset: None,
            unions: Vec::new(),
            lock: false,
            soft: None,
            trashed_only: false,
            _row: PhantomData,
        }
    }

    /// The same query, reading rows into another type.
    pub fn cast<U: DeserializeOwned>(self) -> Query<U> {
        Query {
            table: self.table,
            columns: self.columns,
            distinct: self.distinct,
            joins: self.joins,
            wheres: self.wheres,
            groups: self.groups,
            havings: self.havings,
            orders: self.orders,
            limit: self.limit,
            offset: self.offset,
            unions: self.unions,
            lock: self.lock,
            soft: self.soft,
            trashed_only: self.trashed_only,
            _row: PhantomData,
        }
    }

    /// Leaves out rows whose `column` is set: what soft-deleting models use.
    pub fn without_deleted(mut self, column: &str) -> Self {
        self.soft = Some(format!("{}.{column}", self.table));
        self.trashed_only = false;
        self
    }

    /// Includes soft-deleted rows.
    pub fn with_trashed(mut self) -> Self {
        self.soft = None;
        self.trashed_only = false;
        self
    }

    /// Only soft-deleted rows.
    pub fn only_trashed(mut self) -> Self {
        // Kept apart from `wheres`, like the soft-delete check itself, so an `or_where` can't escape it.
        self.trashed_only = self.soft.is_some();
        self
    }

    pub fn table_name(&self) -> &str {
        &self.table
    }

    // ---- building ----

    pub fn select(mut self, columns: &[&str]) -> Self {
        self.columns = columns.iter().map(|c| c.to_string()).collect();
        self
    }

    pub fn add_select(mut self, column: &str) -> Self {
        self.columns.push(column.to_string());
        self
    }

    pub fn distinct(mut self) -> Self {
        self.distinct = true;
        self
    }

    /// `where column = value`. A `None`/null value becomes `IS NULL`.
    pub fn where_(self, column: &str, value: impl Serialize) -> Self {
        self.where_op(column, "=", value)
    }

    /// `where column <op> value`, such as `where_op("votes", ">", 100)`.
    pub fn where_op(mut self, column: &str, op: &str, value: impl Serialize) -> Self {
        let value = to_value(value);
        self.wheres.push(basic(false, column, op, value));
        self
    }

    pub fn or_where(mut self, column: &str, value: impl Serialize) -> Self {
        self.wheres.push(basic(true, column, "=", to_value(value)));
        self
    }

    pub fn or_where_op(mut self, column: &str, op: &str, value: impl Serialize) -> Self {
        self.wheres.push(basic(true, column, op, to_value(value)));
        self
    }

    pub fn where_not(self, column: &str, value: impl Serialize) -> Self {
        self.where_op(column, "!=", value)
    }

    pub fn where_in<V: Serialize>(mut self, column: &str, values: impl IntoIterator<Item = V>) -> Self {
        let values = values.into_iter().map(to_value).collect();
        self.wheres.push(Where::In { or: false, column: column.into(), values, not: false });
        self
    }

    pub fn where_not_in<V: Serialize>(mut self, column: &str, values: impl IntoIterator<Item = V>) -> Self {
        let values = values.into_iter().map(to_value).collect();
        self.wheres.push(Where::In { or: false, column: column.into(), values, not: true });
        self
    }

    pub fn where_null(mut self, column: &str) -> Self {
        self.wheres.push(Where::Null { or: false, column: column.into(), not: false });
        self
    }

    pub fn where_not_null(mut self, column: &str) -> Self {
        self.wheres.push(Where::Null { or: false, column: column.into(), not: true });
        self
    }

    pub fn where_between(mut self, column: &str, low: impl Serialize, high: impl Serialize) -> Self {
        self.wheres.push(Where::Between { or: false, column: column.into(), low: to_value(low), high: to_value(high) });
        self
    }

    /// Compares two columns: `where_column("updated_at", ">", "created_at")`.
    pub fn where_column(mut self, first: &str, op: &str, second: &str) -> Self {
        let op = check_operator(op);
        self.wheres.push(Where::Column { or: false, first: first.into(), op, second: second.into() });
        self
    }

    /// Raw SQL with `?` for each value.
    pub fn where_raw(mut self, sql: &str, binds: &[Value]) -> Self {
        self.wheres.push(Where::Raw { or: false, sql: sql.into(), binds: binds.to_vec() });
        self
    }

    /// A bracketed group: `.where_group(|q| q.where_("a", 1).or_where("b", 2))`.
    pub fn where_group(mut self, f: impl FnOnce(Query<Row>) -> Query<Row>) -> Self {
        let inner = f(Query::new(&self.table));
        // An empty group would compile to `()`, which no database accepts.
        if !inner.wheres.is_empty() {
            self.wheres.push(Where::Group { or: false, wheres: inner.wheres });
        }
        self
    }

    pub fn or_where_group(mut self, f: impl FnOnce(Query<Row>) -> Query<Row>) -> Self {
        let inner = f(Query::new(&self.table));
        if !inner.wheres.is_empty() {
            self.wheres.push(Where::Group { or: true, wheres: inner.wheres });
        }
        self
    }

    /// `where column in (subquery)`: `.where_in_query("user_id", DB::table("users").select(&["id"]).where_("active", true))`.
    pub fn where_in_query(mut self, column: &str, query: Query<Row>) -> Self {
        self.wheres.push(Where::InQuery { or: false, column: column.into(), query: Box::new(query), not: false });
        self
    }

    pub fn where_not_in_query(mut self, column: &str, query: Query<Row>) -> Self {
        self.wheres.push(Where::InQuery { or: false, column: column.into(), query: Box::new(query), not: true });
        self
    }

    /// `where exists (subquery)`; use `where_column` inside to link it to this table.
    pub fn where_exists(mut self, query: Query<Row>) -> Self {
        self.wheres.push(Where::Exists { or: false, query: Box::new(query), not: false });
        self
    }

    pub fn where_not_exists(mut self, query: Query<Row>) -> Self {
        self.wheres.push(Where::Exists { or: false, query: Box::new(query), not: true });
        self
    }

    /// Rows with at least one related row matching `f`:
    /// `Post::query().where_has("comments", "post_id", |q| q.where_("approved", true))`.
    pub fn where_has(self, related: &str, foreign_key: &str, f: impl FnOnce(Query<Row>) -> Query<Row>) -> Self {
        let link = f(Query::new(related).select(&["1"]).where_column(
            &format!("{related}.{foreign_key}"),
            "=",
            &format!("{}.id", self.table),
        ));
        self.where_exists(link)
    }

    /// Rows with no related rows: `Post::query().doesnt_have("comments", "post_id")`.
    pub fn doesnt_have(self, related: &str, foreign_key: &str) -> Self {
        let link = Query::new(related).select(&["1"]).where_column(
            &format!("{related}.{foreign_key}"),
            "=",
            &format!("{}.id", self.table),
        );
        self.where_not_exists(link)
    }

    /// Adds `<related>_count`, the number of related rows. The model needs a field
    /// for it, such as `#[serde(default)] comments_count: i64`.
    pub fn with_count(mut self, related: &str, foreign_key: &str) -> Self {
        let d = driver();
        let q = |n: &str| crate::grammar::quote(d, n);
        if self.columns.is_empty() {
            self.columns.push(format!("{}.*", self.table));
        }
        self.columns.push(format!(
            "{RAW}(SELECT COUNT(*) FROM {} WHERE {}.{} = {}.{}) AS {}",
            q(related),
            q(related),
            q(foreign_key),
            q(&self.table),
            q("id"),
            q(&format!("{}_count", related.rsplit('.').next().unwrap_or(related)))
        ));
        self
    }

    /// Compares a value inside a JSON column: `.where_json("settings->theme", "dark")`.
    pub fn where_json(self, path: &str, value: impl Serialize) -> Self {
        let (column, keys) = path.split_once("->").unwrap_or((path, ""));
        let keys: Vec<&str> = keys.split("->").filter(|k| !k.is_empty()).collect();
        let clean = |s: &str| s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect::<String>();
        let col = crate::grammar::quote(driver(), column);
        let json_path = format!("$.{}", keys.iter().map(|k| clean(k)).collect::<Vec<_>>().join("."));
        let expr = match driver() {
            Driver::Sqlite => format!("CAST(json_extract({col}, '{json_path}') AS TEXT)"),
            Driver::MySql => format!("JSON_UNQUOTE(JSON_EXTRACT({col}, '{json_path}'))"),
            Driver::Postgres => {
                let keys: Vec<String> = keys.iter().map(|k| format!("'{}'", clean(k))).collect();
                format!("(CAST({col} AS JSONB) #>> ARRAY[{}])", keys.join(", "))
            }
        };
        let text = match to_value(value) {
            Value::String(s) => s,
            other => other.to_string(),
        };
        self.where_raw(&format!("{expr} = ?"), &[Value::String(text)])
    }

    /// Adds another query's rows (same columns): `UNION`, or with `all`, `UNION ALL`.
    pub fn union(mut self, other: Query<Row>, all: bool) -> Self {
        self.unions.push((other, all));
        self
    }

    /// Locks the rows read until the transaction ends (`FOR UPDATE`; SQLite locks the whole database anyway).
    pub fn lock_for_update(mut self) -> Self {
        self.lock = true;
        self
    }

    /// Applies a reusable piece of query:
    ///
    /// ```ignore
    /// fn published(q: Query<Post>) -> Query<Post> { q.where_("published", true) }
    /// Post::query().scope(published).latest("id").get().await?;
    /// ```
    pub fn scope(self, f: impl FnOnce(Self) -> Self) -> Self {
        f(self)
    }

    /// Adds clauses only when `condition` holds.
    pub fn when(self, condition: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if condition {
            f(self)
        } else {
            self
        }
    }

    pub fn join(self, table: &str, first: &str, op: &str, second: &str) -> Self {
        self.add_join("INNER", table, first, op, second)
    }

    pub fn left_join(self, table: &str, first: &str, op: &str, second: &str) -> Self {
        self.add_join("LEFT", table, first, op, second)
    }

    fn add_join(mut self, kind: &'static str, table: &str, first: &str, op: &str, second: &str) -> Self {
        let op = check_operator(op);
        self.joins.push(Join { kind, table: table.into(), first: first.into(), op, second: second.into() });
        self
    }

    pub fn group_by(mut self, columns: &[&str]) -> Self {
        self.groups.extend(columns.iter().map(|c| c.to_string()));
        self
    }

    /// `having <expression> <op> value`, such as `having("count(*)", ">", 5)`.
    pub fn having(mut self, column: &str, op: &str, value: impl Serialize) -> Self {
        self.havings.push(basic(false, column, op, to_value(value)));
        self
    }

    /// `direction` is `asc` or `desc`.
    pub fn order_by(mut self, column: &str, direction: &str) -> Self {
        let dir = if direction.eq_ignore_ascii_case("desc") { "DESC" } else { "ASC" };
        self.orders.push((column.to_string(), dir));
        self
    }

    /// Newest first, by `column` (`created_at` is usual; `id` works too).
    pub fn latest(self, column: &str) -> Self {
        self.order_by(column, "desc")
    }

    pub fn oldest(self, column: &str) -> Self {
        self.order_by(column, "asc")
    }

    pub fn in_random_order(mut self) -> Self {
        let f = if driver() == Driver::MySql { "RAND()" } else { "RANDOM()" };
        self.orders.push((f.to_string(), ""));
        self
    }

    /// Databases store LIMIT and OFFSET as signed 64-bit numbers; anything larger is an error there, not "no rows".
    pub fn limit(mut self, n: u64) -> Self {
        self.limit = Some(n.min(i64::MAX as u64));
        self
    }

    pub fn take(self, n: u64) -> Self {
        self.limit(n)
    }

    pub fn offset(mut self, n: u64) -> Self {
        self.offset = Some(n.min(i64::MAX as u64));
        self
    }

    pub fn skip(self, n: u64) -> Self {
        self.offset(n)
    }

    /// Page `page` (from 1) of `per_page` rows.
    pub fn for_page(self, page: u64, per_page: u64) -> Self {
        self.offset(page.saturating_sub(1).saturating_mul(per_page)).limit(per_page)
    }

    // ---- reading ----

    pub async fn get(self) -> Result<Vec<T>> {
        let rows = conn::fetch(self.compile_select(None)).await?;
        rows.iter().map(|r| from_row(row_to_map(r)).map_err(Error::from)).collect()
    }

    pub async fn first(self) -> Result<Option<T>> {
        Ok(self.limit(1).get().await?.into_iter().next())
    }

    /// The first row, or a not-found error (a 404 when a handler returns it).
    pub async fn first_or_fail(self) -> Result<T> {
        let table = self.table.clone();
        self.first().await?.ok_or_else(|| Error::NotFound(rustvel_core::NotFound(table)))
    }

    pub async fn first_where(self, column: &str, value: impl Serialize) -> Result<Option<T>> {
        self.where_(column, value).first().await
    }

    /// The row whose `id` is `id`.
    pub async fn find(self, id: impl Serialize) -> Result<Option<T>> {
        let column = format!("{}.id", self.table);
        self.where_(&column, id).first().await
    }

    /// One column of the first row.
    pub async fn value(self, column: &str) -> Result<Option<Value>> {
        let row = self.select(&[column]).limit(1).cast::<Row>().get().await?.into_iter().next();
        Ok(row.and_then(|r| r.into_iter().next().map(|(_, v)| v)))
    }

    /// One column of every row.
    pub async fn pluck(self, column: &str) -> Result<Vec<Value>> {
        let rows = self.select(&[column]).cast::<Row>().get().await?;
        Ok(rows.into_iter().filter_map(|r| r.into_iter().next().map(|(_, v)| v)).collect())
    }

    pub async fn count(self) -> Result<i64> {
        Ok(self.aggregate("COUNT", "*").await?.map(|v| v as i64).unwrap_or(0))
    }

    pub async fn sum(self, column: &str) -> Result<f64> {
        Ok(self.aggregate("SUM", column).await?.unwrap_or(0.0))
    }

    pub async fn avg(self, column: &str) -> Result<Option<f64>> {
        self.aggregate("AVG", column).await
    }

    pub async fn min(self, column: &str) -> Result<Option<f64>> {
        self.aggregate("MIN", column).await
    }

    pub async fn max(self, column: &str) -> Result<Option<f64>> {
        self.aggregate("MAX", column).await
    }

    pub async fn exists(self) -> Result<bool> {
        let sql = self.select(&["1"]).limit(1).compile_select(None);
        Ok(!conn::fetch(sql).await?.is_empty())
    }

    pub async fn doesnt_exist(self) -> Result<bool> {
        Ok(!self.exists().await?)
    }

    async fn aggregate(mut self, function: &str, column: &str) -> Result<Option<f64>> {
        self.orders.clear();
        let col = if column == "*" { "*".to_string() } else { crate::grammar::quote(driver(), column) };
        // SUM and AVG come back as DECIMAL/NUMERIC on Postgres and MySQL; a double reads everywhere.
        let expr = match (function, driver()) {
            ("COUNT", _) => format!("COUNT({col})"),
            (f, Driver::Postgres) => format!("CAST({f}({col}) AS DOUBLE PRECISION)"),
            (f, Driver::MySql) => format!("CAST({f}({col}) AS DOUBLE)"),
            (f, Driver::Sqlite) => format!("CAST({f}({col}) AS REAL)"),
        };
        let grouped = self.distinct || !self.groups.is_empty() || !self.unions.is_empty();
        let sql = if grouped && function == "COUNT" {
            // COUNT(*) beside GROUP BY counts each group's rows, and DISTINCT/UNION apply after it: count the
            // finished rows instead.
            let mut sql = Sql::new(driver());
            sql.push(&format!("SELECT {expr} AS aggregate FROM ("));
            self.write_select(&mut sql, None);
            sql.push(") AS aggregate_rows");
            sql
        } else {
            self.compile_select(Some(&format!("{expr} AS aggregate")))
        };
        let rows = conn::fetch(sql).await?;
        let Some(row) = rows.first() else { return Ok(None) };
        let value = row_to_map(row).remove("aggregate").unwrap_or(Value::Null);
        Ok(match value {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => s.parse().ok(),
            _ => None,
        })
    }

    /// One page of results with the totals a pager needs.
    pub async fn paginate(self, per_page: u64, page: u64) -> Result<Page<T>> {
        let per_page = per_page.max(1);
        let page = page.max(1);
        let mut counter = self.clone();
        counter.orders.clear();
        counter.limit = None;
        counter.offset = None;
        let total = counter.count().await? as u64;
        let data = self.for_page(page, per_page).get().await?;
        Ok(Page::new(data, total, per_page, page))
    }

    /// Pages by key instead of page number, which stays fast on big tables: pass the last page's `next_cursor`.
    pub async fn cursor_paginate(self, per_page: u64, after: Option<i64>) -> Result<CursorPage<T>>
    where
        T: Serialize,
    {
        let key = format!("{}.id", self.table);
        let rows = self
            .when(after.is_some(), |q| q.where_op(&key, ">", after))
            .order_by(&key, "asc")
            .limit(per_page.saturating_add(1))
            .get()
            .await?;
        let more = rows.len() as u64 > per_page;
        let data: Vec<T> = rows.into_iter().take(per_page as usize).collect();
        let next_cursor = if more {
            data.last().and_then(|r| crate::query::to_map(r).ok()).and_then(|m| m.get("id").and_then(Value::as_i64))
        } else {
            None
        };
        Ok(CursorPage { data, next_cursor })
    }

    /// Calls `f` with `size` rows at a time, so a big table never sits in memory at once.
    pub async fn chunk<F>(self, size: u64, mut f: F) -> Result<()>
    where
        F: FnMut(Vec<T>) -> Result<()>,
    {
        // A size of 0 would fetch nothing forever.
        let size = size.max(1);
        let mut page = 1;
        loop {
            let rows = self.clone().for_page(page, size).get().await?;
            let done = (rows.len() as u64) < size;
            if !rows.is_empty() {
                f(rows)?;
            }
            if done {
                return Ok(());
            }
            page += 1;
        }
    }

    // ---- writing ----

    /// Inserts one row; returns the number inserted.
    pub async fn insert(self, row: impl Serialize) -> Result<u64> {
        let sql = self.compile_insert(&[to_map(row)?], false);
        Ok(conn::run(sql).await?.rows_affected())
    }

    /// Inserts rows, updating `update` columns where a row with the same `unique_by` values exists already.
    /// `unique_by` needs a unique index or key.
    pub async fn upsert<R: Serialize>(
        self,
        rows: impl IntoIterator<Item = R>,
        unique_by: &[&str],
        update: &[&str],
    ) -> Result<u64> {
        let rows: Vec<Map<String, Value>> = rows.into_iter().map(to_map).collect::<Result<_>>()?;
        if rows.is_empty() {
            return Ok(0);
        }
        let mut sql = self.compile_insert(&rows, false);
        let d = sql.driver;
        let q = |n: &str| crate::grammar::quote(d, n);
        let sets: Vec<String> = update
            .iter()
            .map(|c| match d {
                Driver::MySql => format!("{} = VALUES({})", q(c), q(c)),
                _ => format!("{} = excluded.{}", q(c), q(c)),
            })
            .collect();
        match d {
            Driver::MySql => sql.push(&format!(" ON DUPLICATE KEY UPDATE {}", sets.join(", "))),
            _ => sql.push(&format!(
                " ON CONFLICT ({}) DO UPDATE SET {}",
                unique_by.iter().map(|c| q(c)).collect::<Vec<_>>().join(", "),
                sets.join(", ")
            )),
        };
        Ok(conn::run(sql).await?.rows_affected())
    }

    /// Inserts several rows at once. They must all have the same columns.
    pub async fn insert_many<R: Serialize>(self, rows: impl IntoIterator<Item = R>) -> Result<u64> {
        let rows: Vec<Map<String, Value>> = rows.into_iter().map(to_map).collect::<Result<_>>()?;
        if rows.is_empty() {
            return Ok(0);
        }
        Ok(conn::run(self.compile_insert(&rows, false)).await?.rows_affected())
    }

    /// Inserts a row and returns its new `id`.
    pub async fn insert_get_id(self, row: impl Serialize) -> Result<i64> {
        let sql = self.compile_insert(&[to_map(row)?], true);
        if sql.driver != Driver::MySql {
            let rows = conn::fetch(sql).await?;
            let row = rows.first().ok_or_else(|| Error::Decode("INSERT returned no id".into()))?;
            return Ok(row.try_get::<i64, _>(0)?);
        }
        conn::run(sql).await?.last_insert_id().ok_or_else(|| Error::Decode("the database gave no new id".into()))
    }

    /// Updates every matching row; returns how many changed.
    pub async fn update(self, values: impl Serialize) -> Result<u64> {
        let values = to_map(values)?;
        if values.is_empty() {
            return Ok(0);
        }
        let mut sql = Sql::new(driver());
        sql.push("UPDATE ").ident(&self.table).push(" SET ");
        for (i, (column, value)) in values.iter().enumerate() {
            if i > 0 {
                sql.push(", ");
            }
            sql.ident(column).push(" = ").value(value);
        }
        self.compile_wheres(&mut sql);
        Ok(conn::run(sql).await?.rows_affected())
    }

    /// Adds `by` to a column on every matching row.
    pub async fn increment(self, column: &str, by: i64) -> Result<u64> {
        let mut sql = Sql::new(driver());
        sql.push("UPDATE ").ident(&self.table).push(" SET ").ident(column).push(" = ").ident(column).push(" + ");
        sql.value(&Value::from(by));
        self.compile_wheres(&mut sql);
        Ok(conn::run(sql).await?.rows_affected())
    }

    pub async fn decrement(self, column: &str, by: i64) -> Result<u64> {
        self.increment(column, -by).await
    }

    /// Deletes every matching row; returns how many went.
    pub async fn delete(self) -> Result<u64> {
        let mut sql = Sql::new(driver());
        sql.push("DELETE FROM ").ident(&self.table);
        self.compile_wheres(&mut sql);
        Ok(conn::run(sql).await?.rows_affected())
    }

    /// Empties the table.
    pub async fn truncate(self) -> Result<()> {
        let mut sql = Sql::new(driver());
        match sql.driver {
            Driver::Sqlite => sql.push("DELETE FROM ").ident(&self.table),
            _ => sql.push("TRUNCATE TABLE ").ident(&self.table),
        };
        conn::run(sql).await?;
        Ok(())
    }

    // ---- SQL ----

    /// The SELECT this query would run, for debugging: `(sql, values)`.
    pub fn to_sql(&self) -> (String, Vec<Value>) {
        let sql = self.compile_select(None);
        (sql.text, sql.binds)
    }

    fn compile_select(&self, aggregate: Option<&str>) -> Sql {
        let mut sql = Sql::new(driver());
        self.write_select(&mut sql, aggregate);
        sql
    }

    fn write_select(&self, sql: &mut Sql, aggregate: Option<&str>) {
        sql.push(if self.distinct { "SELECT DISTINCT " } else { "SELECT " });
        match aggregate {
            Some(expr) => {
                sql.push(expr);
            }
            None if self.columns.is_empty() => {
                sql.push("*");
            }
            None => {
                for (i, c) in self.columns.iter().enumerate() {
                    if i > 0 {
                        sql.push(", ");
                    }
                    match c.strip_prefix(RAW) {
                        Some(raw) => sql.push(raw),
                        None => sql.ident(c),
                    };
                }
            }
        }
        sql.push(" FROM ").ident(&self.table);
        for j in &self.joins {
            sql.push(&format!(" {} JOIN ", j.kind)).ident(&j.table).push(" ON ").ident(&j.first);
            sql.push(&format!(" {} ", j.op)).ident(&j.second);
        }
        self.compile_wheres(sql);
        if !self.groups.is_empty() {
            sql.push(" GROUP BY ");
            for (i, g) in self.groups.iter().enumerate() {
                if i > 0 {
                    sql.push(", ");
                }
                sql.ident(g);
            }
        }
        if !self.havings.is_empty() {
            sql.push(" HAVING ");
            compile_list(sql, &self.havings);
        }
        for (other, all) in &self.unions {
            sql.push(if *all { " UNION ALL " } else { " UNION " });
            other.write_select(sql, None);
        }
        if !self.orders.is_empty() && aggregate.is_none() {
            sql.push(" ORDER BY ");
            for (i, (c, dir)) in self.orders.iter().enumerate() {
                if i > 0 {
                    sql.push(", ");
                }
                sql.ident(c);
                if !dir.is_empty() {
                    sql.push(" ").push(dir);
                }
            }
        }
        match (self.limit, self.offset, sql.driver) {
            (Some(l), _, _) => {
                sql.push(&format!(" LIMIT {l}"));
            }
            (None, Some(_), Driver::Sqlite) => {
                sql.push(" LIMIT -1");
            }
            (None, Some(_), Driver::MySql) => {
                sql.push(" LIMIT 18446744073709551615");
            }
            _ => {}
        }
        if let Some(o) = self.offset {
            sql.push(&format!(" OFFSET {o}"));
        }
        if self.lock && sql.driver != Driver::Sqlite {
            sql.push(" FOR UPDATE");
        }
    }

    fn compile_wheres(&self, sql: &mut Sql) {
        let check = if self.trashed_only { " IS NOT NULL" } else { " IS NULL" };
        match (&self.soft, self.wheres.is_empty()) {
            (None, true) => {}
            (None, false) => {
                sql.push(" WHERE ");
                compile_list(sql, &self.wheres);
            }
            (Some(column), true) => {
                sql.push(" WHERE ").ident(column).push(check);
            }
            (Some(column), false) => {
                sql.push(" WHERE (");
                compile_list(sql, &self.wheres);
                sql.push(") AND ").ident(column).push(check);
            }
        }
    }

    fn compile_insert(&self, rows: &[Map<String, Value>], returning_id: bool) -> Sql {
        let mut sql = Sql::new(driver());
        let columns: Vec<&String> = rows[0].keys().collect();
        sql.push("INSERT INTO ").ident(&self.table).push(" (");
        for (i, c) in columns.iter().enumerate() {
            if i > 0 {
                sql.push(", ");
            }
            sql.ident(c);
        }
        sql.push(") VALUES ");
        for (r, row) in rows.iter().enumerate() {
            sql.push(if r > 0 { ", (" } else { "(" });
            for (i, c) in columns.iter().enumerate() {
                if i > 0 {
                    sql.push(", ");
                }
                sql.value(row.get(*c).unwrap_or(&Value::Null));
            }
            sql.push(")");
        }
        if returning_id && sql.driver != Driver::MySql {
            sql.push(" RETURNING ").ident("id");
        }
        sql
    }
}

/// Marks a select column the framework built itself, written as it is rather than quoted.
const RAW: &str = "\u{0}";

/// One page from [`Query::cursor_paginate`].
#[derive(Debug, Clone, Serialize)]
pub struct CursorPage<T> {
    pub data: Vec<T>,
    /// Pass this to get the next page; `None` on the last.
    pub next_cursor: Option<i64>,
}

fn basic(or: bool, column: &str, op: &str, value: Value) -> Where {
    let op = check_operator(op);
    if value.is_null() && matches!(op.as_str(), "=" | "!=" | "<>") {
        return Where::Null { or, column: column.into(), not: op != "=" };
    }
    Where::Basic { or, column: column.into(), op, value }
}

fn compile_list(sql: &mut Sql, wheres: &[Where]) {
    for (i, w) in wheres.iter().enumerate() {
        if i > 0 {
            sql.push(if w.is_or() { " OR " } else { " AND " });
        }
        match w {
            Where::Basic { column, op, value, .. } => {
                sql.ident(column).push(&format!(" {} ", op.to_uppercase())).value(value);
            }
            Where::In { column, values, not, .. } => {
                if values.is_empty() {
                    sql.push(if *not { "1 = 1" } else { "1 = 0" });
                    continue;
                }
                sql.ident(column).push(if *not { " NOT IN (" } else { " IN (" });
                for (j, v) in values.iter().enumerate() {
                    if j > 0 {
                        sql.push(", ");
                    }
                    sql.value(v);
                }
                sql.push(")");
            }
            Where::Null { column, not, .. } => {
                sql.ident(column).push(if *not { " IS NOT NULL" } else { " IS NULL" });
            }
            Where::Between { column, low, high, .. } => {
                sql.ident(column).push(" BETWEEN ").value(low).push(" AND ").value(high);
            }
            Where::Column { first, op, second, .. } => {
                sql.ident(first).push(&format!(" {op} ")).ident(second);
            }
            Where::Raw { sql: raw, binds, .. } => {
                sql.push("(");
                sql.push_raw(raw, binds);
                sql.push(")");
            }
            Where::InQuery { column, query, not, .. } => {
                sql.ident(column).push(if *not { " NOT IN (" } else { " IN (" });
                query.write_select(sql, None);
                sql.push(")");
            }
            Where::Exists { query, not, .. } => {
                sql.push(if *not { "NOT EXISTS (" } else { "EXISTS (" });
                query.write_select(sql, None);
                sql.push(")");
            }
            Where::Group { wheres, .. } => {
                sql.push("(");
                compile_list(sql, wheres);
                sql.push(")");
            }
        }
    }
}

fn to_value(value: impl Serialize) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

pub(crate) fn to_map(value: impl Serialize) -> Result<Map<String, Value>> {
    match serde_json::to_value(value)? {
        Value::Object(map) => Ok(map),
        other => Err(Error::Decode(format!("expected named fields to write, got {other}"))),
    }
}
