# Migrations and seeding

```sh
rustvel make:migration create_posts_table
```

```rust
pub struct CreatePostsTable;

impl Migration for CreatePostsTable {
    fn name(&self) -> &'static str {
        "2026_11_30_120000_create_posts_table"
    }

    fn up(&self, s: &mut Schema) {
        s.create("posts", |t| {
            t.id();
            t.foreign_id("user_id").constrained("users").cascade_on_delete();
            t.string("title", 200);
            t.string("slug", 200).unique();
            t.text("body").nullable();
            t.boolean("published").default(false);
            t.integer("views").default(0);
            t.timestamps();
            t.index(&["published", "created_at"]);
        });
    }

    fn down(&self, s: &mut Schema) {
        s.drop_if_exists("posts");
    }
}
```

The generator also lists the migration in `database/migrations/mod.rs`. Migrations run in name order.

## Columns

`id`, `string(name, length)`, `text`, `integer`, `big_integer`, `boolean`, `double`, `date`, `datetime`, `json`, `uuid`, `binary`, `foreign_id`, `timestamps()`, `soft_deletes()`, `remember_token()`.

Modifiers: `.nullable()`, `.default(value)`, `.unique()`, `.constrained("table")`, `.references("column", "table")`, `.cascade_on_delete()`, `.null_on_delete()`.

Table-level: `t.index(&[..])`, `t.unique(&[..])`, `t.primary(&[..])`.

## Changing tables

```rust
s.table("users", |t| {
    t.string("phone", 30).nullable();
    t.drop_column("fax");
    t.rename_column("name", "full_name");
    t.index(&["phone"]);
});
s.rename("posts", "articles");
s.raw("CREATE VIEW ...");
```

## Commands

```sh
rustvel migrate                    # run what hasn't run
rustvel migrate:status
rustvel migrate:rollback [--step 2]
rustvel migrate:reset
rustvel migrate:fresh [--seed]     # drop every table and start again
rustvel db:seed
rustvel db:wipe
```

## Framework tables

Add these to `all()` when you use the feature (the starter has them):

| Migration | Tables |
|---|---|
| `rustvel::auth::AuthTables` | `password_reset_tokens`, `personal_access_tokens` |
| `rustvel::queue::JobsTables` | `jobs`, `failed_jobs` |
| `rustvel::mail::NotificationsTable` | `notifications` |

## Seeding

`database/seeders/mod.rs` has `run()`, called by `rustvel db:seed` and `migrate --seed`:

```rust
pub async fn run() -> rustvel::db::Result<()> {
    for i in 1..=20 {
        Post::create(json_value!({ "user_id": 1, "title": format!("Post {i}") })).await?;
    }
    Ok(())
}
```
