use rustvel::prelude::*;

#[derive(Debug, Clone, Model, Serialize, Deserialize)]
#[model(hidden = "password, remember_token")]
pub struct User {
    pub id: i64,
    pub name: String,
    pub email: String,
    /// A bcrypt hash. `public()` leaves it out of API responses.
    pub password: String,
    pub remember_token: Option<String>,
    pub email_verified_at: Option<DateTime>,
    pub created_at: Option<DateTime>,
    pub updated_at: Option<DateTime>,
}

/// Made-up users for tests and seeding: `factory::<User>().count(10).create().await?`.
impl Factory for User {
    fn definition() -> Value {
        json_value!({
            "name": fake::name(),
            "email": fake::unique_email(),
            // "password", made once with a low cost so tests stay fast
            "password": "$2b$04$Q6kMPRRtGzc7/r.O.euWHuEnxFYxQRZ37PwKGkdlwefnS7hV39THW",
            "email_verified_at": rustvel::core::time::now(),
        })
    }
}

impl mail::Notifiable for User {
    fn notification_id(&self) -> i64 {
        self.id
    }

    fn route_mail(&self) -> Option<String> {
        Some(self.email.clone())
    }
}
