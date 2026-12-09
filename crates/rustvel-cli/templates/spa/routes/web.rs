use rustvel::prelude::*;

use crate::controllers::spa_controller as spa;

/// The pages of the React app (resources/js/router.tsx). Each is the same HTML shell, so opening or reloading one
/// works. Anything not listed here is a real 404.
const PAGES: [&str; 4] = ["/", "/login", "/register", "/dashboard"];

pub fn web() {
    for page in PAGES {
        route::get(page, spa::shell);
    }

    // The JSON the app talks to. Sessions and the CSRF check work as for any web route.
    route::get("/auth/me", spa::me);
    route::post("/auth/login", spa::login).middleware(throttle(5, 1));
    route::post("/auth/register", spa::register).middleware(throttle(10, 1));

    route::middleware(auth::authenticate).group(|| {
        route::post("/auth/logout", spa::logout);
        route::get("/data/tokens", spa::tokens);
        route::post("/data/tokens", spa::create_token);
        route::delete("/data/tokens/{id}", spa::revoke_token);
    });
}
