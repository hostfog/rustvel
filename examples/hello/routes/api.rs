use rustvel::prelude::*;

use crate::controllers::home_controller;
use crate::middleware::{api_token, no_cache};

pub fn api() {
    route::prefix("/api").name("api.").middleware(no_cache).group(|| {
        route::get("/ping", home_controller::ping).name("ping");

        route::middleware(api_token).group(|| {
            route::get("/me", home_controller::me).name("me");
        });
    });
}
