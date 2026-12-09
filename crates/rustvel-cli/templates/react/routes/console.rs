use rustvel::prelude::*;

use crate::jobs::SendWelcomeMail;

/// Runs at start: register jobs and event listeners, and schedule tasks.
pub fn console() {
    queue::register::<SendWelcomeMail>();

    // Who may see the users table: the first account here. Change it to your own rule, such as a role column.
    gate::define("view-users", |user, _| async move { user == Some(1) });

    // schedule::command("queue:work --once").every_minute();
    // schedule::call("tidy up", || async { Ok::<(), String>(()) }).daily_at("03:00").timezone("Europe/London");
}
