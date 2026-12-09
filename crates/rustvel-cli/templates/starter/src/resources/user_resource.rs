use rustvel::prelude::*;

use crate::models::User;

/// What a user looks like in the API. The password and tokens never leave the server.
pub struct UserResource;

impl Resource for UserResource {
    type Item = User;

    fn to_json(user: &User) -> Value {
        json_value!({
            "id": user.id,
            "name": user.name,
            "email": user.email,
            "verified": user.email_verified_at.is_some(),
            "joined": user.created_at,
        })
    }
}
