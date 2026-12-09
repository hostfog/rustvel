use rustvel::prelude::*;

use crate::controllers::api_controller;

/// Routes here live under /api and use tokens, not sessions.
/// Send the token as `Authorization: Bearer <token>`.
pub fn api() {
    route::post("/register", api_controller::register).middleware(throttle(10, 1));
    route::post("/tokens", api_controller::create_token).middleware(throttle(5, 1));

    route::middleware(auth::token).group(|| {
        route::get("/user", api_controller::user);
        route::post("/logout", api_controller::logout);
    });
}
