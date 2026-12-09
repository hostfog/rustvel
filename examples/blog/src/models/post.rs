use rustvel::prelude::*;

/// A row of the `posts` table.
#[derive(Debug, Clone, Model, Serialize, Deserialize)]
pub struct Post {
    pub id: i64,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}
