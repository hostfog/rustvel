use rustvel::prelude::*;

mod add_slug_to_posts;
mod create_posts_table;
mod create_users_table;

/// Every migration, in any order: they run sorted by name.
pub fn all() -> Vec<Box<dyn Migration>> {
    vec![
        Box::new(create_users_table::CreateUsersTable),
        Box::new(rustvel::auth::AuthTables),
        Box::new(rustvel::queue::JobsTables),
        Box::new(rustvel::mail::NotificationsTable),
        Box::new(create_posts_table::CreatePostsTable),
        Box::new(add_slug_to_posts::AddSlugToPosts),
    ]
}
