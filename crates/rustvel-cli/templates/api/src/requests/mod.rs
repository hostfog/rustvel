use rustvel::prelude::*;

#[derive(Deserialize, Validate)]
pub struct RegisterRequest {
    #[validate("required|max:100")]
    pub name: String,
    #[validate("required|email|max:255|unique:users,email")]
    pub email: String,
    #[validate("required|min:8|confirmed")]
    pub password: String,
    #[validate("nullable|max:100")]
    pub device: Option<String>,
}
