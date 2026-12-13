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
pub struct ForgotPasswordRequest {
    #[validate("required|email")]
    pub email: String,
}

#[derive(Deserialize, Validate)]
pub struct ResetPasswordRequest {
    #[validate("required")]
    pub token: String,
    #[validate("required|email")]
    pub email: String,
    #[validate("required|min:8|confirmed")]
    pub password: String,
}

#[derive(Deserialize, Validate)]
pub struct TwoFactorChallengeRequest {
    #[validate("required")]
    pub code: String,
}

#[derive(Deserialize, Validate)]
pub struct UpdateProfileRequest {
    #[validate("required|max:100")]
    pub name: String,
    #[validate("required|email|max:255")]
    pub email: String,
}

#[derive(Deserialize, Validate)]
pub struct UpdatePasswordRequest {
    #[validate("required")]
    pub current_password: String,
    #[validate("required|min:8|confirmed")]
    pub password: String,
}

#[derive(Deserialize, Validate)]
pub struct ConfirmTwoFactorRequest {
    #[validate("required|digits:6")]
    pub code: String,
}

#[derive(Deserialize, Validate)]
pub struct DisableTwoFactorRequest {
    #[validate("required")]
    pub password: String,
}

#[derive(Deserialize, Validate)]
pub struct CreateTokenRequest {
    #[validate("required|max:100")]
    pub name: String,
}
