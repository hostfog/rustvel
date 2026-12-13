use rustvel::prelude::*;

use crate::controllers::{home_controller, PostController};

pub fn web() {
    route::get("/", rustvel::welcome).name("home");
    route::get("/hello/{name}", home_controller::hello).name("hello");
    route::redirect("/blog", "/posts");

    route::resource("/posts", PostController::default());
}
