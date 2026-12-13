use rustvel::prelude::*;

use crate::models::User;

pub mod account_controller;
pub mod api_controller;
pub mod auth_controller;
pub mod billing_controller;
pub mod home_controller;
pub mod users_controller;

/// Renders a page for the signed-in user. The page gets `user` (without its hidden fields) next to `props`.
pub async fn page(component: &str, props: Value) -> Result {
    let user: User = auth::user().await?.ok_or_else(|| abort(401))?;
    let mut props = props.as_object().cloned().unwrap_or_default();
    props.insert("user".into(), user.public());
    inertia::render(component, Value::Object(props))
}
