//! Model factories: rows of made-up data for tests and seeders.
//!
//! ```ignore
//! impl Factory for User {
//!     fn definition() -> Value {
//!         json!({ "name": fake::name(), "email": fake::unique_email(), "password": "$2b$04$..." })
//!     }
//! }
//!
//! let users = factory::<User>().count(10).create().await?;
//! let admin = factory::<User>().state(json!({ "is_admin": true })).create_one().await?;
//! let unsaved = factory::<User>().count(3).make()?;
//! ```

use serde_json::{Map, Value};

use crate::value::from_row;
use crate::{Error, Model, Result};

pub trait Factory: Model {
    /// One row's values, without the key. Called once per row, so made-up values differ.
    fn definition() -> Value;
}

pub fn factory<M: Factory>() -> Builder<M> {
    Builder { count: 1, states: Vec::new(), sequence: None, _model: std::marker::PhantomData }
}

pub struct Builder<M> {
    count: usize,
    states: Vec<Value>,
    sequence: Option<Box<dyn Fn(usize) -> Value + Send + Sync>>,
    _model: std::marker::PhantomData<fn() -> M>,
}

impl<M: Factory> Builder<M> {
    pub fn count(mut self, count: usize) -> Self {
        self.count = count;
        self
    }

    /// Values that win over the definition's.
    pub fn state(mut self, values: Value) -> Self {
        self.states.push(values);
        self
    }

    /// Values per row, from its position (0, 1, 2...): `.sequence(|i| json!({ "position": i }))`.
    pub fn sequence(mut self, f: impl Fn(usize) -> Value + Send + Sync + 'static) -> Self {
        self.sequence = Some(Box::new(f));
        self
    }

    fn rows(&self) -> Vec<Map<String, Value>> {
        (0..self.count)
            .map(|i| {
                let mut row = match M::definition() {
                    Value::Object(map) => map,
                    _ => Map::new(),
                };
                let extra = self.states.iter().cloned().chain(self.sequence.as_ref().map(|f| f(i)));
                for state in extra {
                    if let Value::Object(map) = state {
                        row.extend(map);
                    }
                }
                row
            })
            .collect()
    }

    /// Models not saved (key 0).
    pub fn make(&self) -> Result<Vec<M>> {
        self.rows()
            .into_iter()
            .map(|mut row| {
                row.entry(M::KEY.to_string()).or_insert(Value::from(0));
                for field in ["created_at", "updated_at", "deleted_at"] {
                    row.entry(field.to_string()).or_insert(Value::Null);
                }
                from_row(row).map_err(Error::from)
            })
            .collect()
    }

    /// Saves the rows and returns the models as stored.
    pub async fn create(&self) -> Result<Vec<M>> {
        let mut out = Vec::with_capacity(self.count);
        for row in self.rows() {
            out.push(M::create(Value::Object(row)).await?);
        }
        Ok(out)
    }

    /// One saved model, whatever `count` says.
    pub async fn create_one(&self) -> Result<M> {
        let row =
            Builder::<M> { count: 1, states: self.states.clone(), sequence: None, _model: std::marker::PhantomData }
                .rows()
                .remove(0);
        M::create(Value::Object(row)).await
    }
}
