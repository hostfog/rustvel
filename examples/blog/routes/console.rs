use rustvel::prelude::*;

use crate::jobs::SendWelcomeMail;

/// Runs at start: register jobs and event listeners, and schedule tasks.
pub fn console() {
    queue::register::<SendWelcomeMail>();

    // Who may do what: gate::authorize("update-post", &post).await? in a handler, or .middleware(can("..."))
    // gate::define("update-post", |user, post| async move { post["user_id"].as_i64() == user });

    // schedule::command("queue:work --once").every_minute();
    // schedule::call("tidy up", || async { Ok::<(), String>(()) }).daily_at("03:00").timezone("Europe/London");
}
