use rustvel::prelude::*;

use crate::controllers::api_controller;

/// Routes here live under /api and use tokens, not sessions.
pub fn api() {
    route::post("/tokens", api_controller::create_token).middleware(throttle(5, 1));

    // Stripe calls this itself, so it has no session and no CSRF token. The signature is what's checked.
    route::post("/stripe/webhook", rustvel::billing::webhook);

    route::middleware(auth::token).group(|| {
        route::get("/user", api_controller::user);
    });
}
