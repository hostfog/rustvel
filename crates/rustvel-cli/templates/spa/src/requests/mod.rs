use rustvel::prelude::*;

// The rules here are also written into resources/js/types/generated.ts by `rustvel types`, so the forms in the
// browser check the same things the server does.

#[derive(Deserialize, Validate)]
pub struct LoginRequest {
    #[validate("required|email")]
    pub email: String,
    #[validate("required")]
    pub password: String,
    #[validate("nullable|boolean")]
    pub remember: Option<bool>,
}

#[derive(Deserialize, Validate)]
pub struct RegisterRequest {
    #[validate("required|max:100")]
    pub name: String,
    #[validate("required|email|max:255|unique:users,email")]
    pub email: String,
    #[validate("required|min:8|confirmed")]
    pub password: String,
}

#[derive(Deserialize, Validate)]
pub struct CreateTokenRequest {
    #[validate("required|max:100")]
    pub name: String,
}
