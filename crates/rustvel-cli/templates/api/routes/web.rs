use rustvel::prelude::*;

use crate::controllers::api_controller;

/// An API has no pages; this answers "is it up, and what is it".
pub fn web() {
    route::get("/", api_controller::index);
}
