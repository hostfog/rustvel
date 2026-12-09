use rustvel::prelude::*;

use crate::models::User;

/// What a user looks like in the API and in tables: the model without its hidden fields.
pub struct UserResource;

impl Resource for UserResource {
    type Item = User;

    fn to_json(user: &User) -> Value {
        user.public()
    }
}
