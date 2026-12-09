use rustvel::prelude::*;

use crate::controllers::{auth_controller as auth_pages, home_controller};

pub fn web() {
    route::get("/", home_controller::welcome).name("home");

    route::middleware(auth::guest_only).group(|| {
        route::get("/login", auth_pages::show_login).name("login");
        route::post("/login", auth_pages::login).middleware(throttle(5, 1));
        route::get("/register", auth_pages::show_register).name("register");
        route::post("/register", auth_pages::register);
        route::get("/forgot-password", auth_pages::show_forgot).name("password.request");
        route::post("/forgot-password", auth_pages::send_reset_link).middleware(throttle(5, 1)).name("password.email");
        route::get("/reset-password/{token}", auth_pages::show_reset).name("password.reset");
        route::post("/reset-password", auth_pages::reset).name("password.update");
    });

    route::middleware(auth::authenticate).group(|| {
        route::get("/email/verify", auth_pages::verify_notice).name("verification.notice");
        route::get("/email/verify/{id}/{hash}", auth_pages::verify).middleware(signed).name("verification.verify");
        route::post("/email/verification-notification", auth_pages::resend_verification)
            .middleware(throttle(6, 1))
            .name("verification.send");
        route::post("/logout", auth_pages::logout).name("logout");
    });

    route::middleware(auth::authenticate).middleware(auth::ensure_verified).group(|| {
        route::resource("/posts", crate::controllers::PostController);
        route::get("/dashboard", home_controller::dashboard).name("dashboard");
    });
}
