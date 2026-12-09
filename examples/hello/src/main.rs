use rustvel::prelude::*;

mod controllers;
mod middleware;
#[path = "../routes/mod.rs"]
mod routes;

fn main() -> std::io::Result<()> {
    App::new().routes(routes::web).routes(routes::api).start()
}
