//! API resources: one place that decides what a model looks like as JSON.
//!
//! ```ignore
//! pub struct PostResource;
//!
//! impl Resource for PostResource {
//!     type Item = Post;
//!     fn to_json(post: &Post) -> Value {
//!         json!({ "id": post.id, "title": post.title, "author": post.user_id })
//!     }
//! }
//!
//! PostResource::make(&post)            // {"data": {...}}
//! PostResource::collection(&posts)     // {"data": [...]}
//! PostResource::paginated(&page)       // {"data": [...], "meta": {...}}
//! ```

use rustvel_db::Page;
use rustvel_http::response::json;
use serde_json::{json, Value};

pub trait Resource {
    type Item;

    fn to_json(item: &Self::Item) -> Value;

    fn make(item: &Self::Item) -> rustvel_http::Result {
        json(json!({ "data": Self::to_json(item) }))
    }

    fn collection(items: &[Self::Item]) -> rustvel_http::Result {
        json(json!({ "data": items.iter().map(Self::to_json).collect::<Vec<_>>() }))
    }

    fn paginated(page: &Page<Self::Item>) -> rustvel_http::Result {
        json(json!({
            "data": page.data.iter().map(Self::to_json).collect::<Vec<_>>(),
            "meta": {
                "current_page": page.current_page,
                "last_page": page.last_page,
                "per_page": page.per_page,
                "total": page.total,
                "from": page.from,
                "to": page.to,
            }
        }))
    }
}
