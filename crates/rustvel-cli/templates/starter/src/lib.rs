use rustvel::prelude::*;

pub mod controllers;
pub mod jobs;
pub mod mail;
pub mod middleware;
pub mod models;
pub mod requests;
pub mod resources;

#[path = "../database/mod.rs"]
pub mod database;
#[path = "../routes/mod.rs"]
pub mod routes;

/// The app: routes, migrations, the seeder and what runs at start.
pub fn app() -> App {
    App::new()
        .web(routes::web)
        .api(routes::api)
        .boot(routes::console)
        .migrations(database::migrations::all)
        .seeder(database::seeders::run)
        .broadcasting()
        .queue_dashboard()       // /rustvel/queues
        .inspector()             // /rustvel/inspector
        .metrics()                 // /rustvel/metrics (all three local-only until a `view-dashboards` gate says otherwise)
}
