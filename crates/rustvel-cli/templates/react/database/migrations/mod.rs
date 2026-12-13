use rustvel::prelude::*;

mod create_users_table;

/// Every migration, in any order: they run sorted by name.
pub fn all() -> Vec<Box<dyn Migration>> {
    vec![
        Box::new(create_users_table::CreateUsersTable),
        Box::new(rustvel::auth::AuthTables),
        Box::new(rustvel::queue::JobsTables),
        Box::new(rustvel::mail::NotificationsTable),
        Box::new(rustvel::billing::SubscriptionsTable),
    ]
}
