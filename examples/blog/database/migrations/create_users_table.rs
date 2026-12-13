use rustvel::prelude::*;

pub struct CreateUsersTable;

impl Migration for CreateUsersTable {
    fn name(&self) -> &'static str {
        "0001_01_01_000000_create_users_table"
    }

    fn up(&self, s: &mut Schema) {
        s.create("users", |t| {
            t.id();
            t.string("name", 100);
            t.string("email", 255).unique();
            t.datetime("email_verified_at").nullable();
            t.string("password", 255);
            t.remember_token();
            t.text("two_factor_secret").nullable();
            t.text("two_factor_recovery_codes").nullable();
            t.datetime("two_factor_confirmed_at").nullable();
            t.timestamps();
        });
    }

    fn down(&self, s: &mut Schema) {
        s.drop_if_exists("users");
    }
}
