use rustvel::prelude::*;

pub struct CreatePostsTable;

impl Migration for CreatePostsTable {
    fn name(&self) -> &'static str {
        "2026_11_30_192138_create_posts_table"
    }

    fn up(&self, s: &mut Schema) {
        s.create("posts", |t| {
            t.id();
            t.timestamps();
        });
    }

    fn down(&self, s: &mut Schema) {
        s.drop_if_exists("posts");
    }
}
