use rustvel::prelude::*;

use crate::controllers::api_controller;

/// Routes here live under /api and use tokens, not sessions.
pub fn api() {
    route::post("/tokens", api_controller::create_token).middleware(throttle(5, 1));

    route::middleware(auth::token).group(|| {
        route::get("/user", api_controller::user);
    });
}
