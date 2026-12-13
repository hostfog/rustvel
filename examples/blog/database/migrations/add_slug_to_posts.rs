use rustvel::prelude::*;

pub struct AddSlugToPosts;

impl Migration for AddSlugToPosts {
    fn name(&self) -> &'static str {
        "2026_11_30_192139_add_slug_to_posts"
    }

    fn up(&self, _s: &mut Schema) {
        // _s.table("posts", |t| { t.string("slug", 200).nullable(); });
    }

    fn down(&self, _s: &mut Schema) {
        // _s.table("posts", |t| t.drop_column("slug"));
    }
}
