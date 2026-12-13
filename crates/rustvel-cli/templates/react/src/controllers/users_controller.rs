use rustvel::prelude::*;

use crate::models::User;
use crate::resources::UserResource;

use super::page;

pub async fn index() -> Result {
    gate::authorize("view-users", ()).await?;
    page("Users/Index", json_value!({})).await
}

/// The table's data, as JSON: `/data/users?search=ann&sort=name&direction=desc&page=2`.
pub async fn data(req: Request) -> Result {
    gate::authorize("view-users", ()).await?;
    let search = req.query("search").unwrap_or_default();
    // Only columns that exist, so a sort can't be turned into something else.
    let sort = match req.query("sort").as_deref() {
        Some("name") => "name",
        Some("email") => "email",
        Some("created_at") => "created_at",
        _ => "id",
    };
    let direction = if req.query("direction").as_deref() == Some("desc") { "desc" } else { "asc" };
    let page: u64 = req.query("page").and_then(|p| p.parse().ok()).unwrap_or(1);
    let like = format!("%{}%", search.replace(['%', '_'], ""));

    let users = User::query()
        .when(!search.is_empty(), |q| q.where_group(|g| g.where_op("name", "like", like.clone()).or_where_op("email", "like", like.clone())))
        .order_by(sort, direction)
        .paginate(10, page)
        .await?;
    UserResource::paginated(&users)
}
