# Admin panel

List, search, sort, create, edit and delete rows, at `/admin`.

```rust
use rustvel::admin::{Field, Panel, Resource};

App::new().web(routes::web).admin(
    Panel::new()
        .title("Blog admin")
        .resource(
            Resource::new("posts", "Posts")
                .field(Field::text("title").rules("required|max:200").searchable())
                .field(Field::textarea("body").rules("required"))
                .field(Field::select("status", &[("draft", "Draft"), ("live", "Live")]).rules("required|in:draft,live"))
                .field(Field::belongs_to("user_id", "users", "email").label("Author").rules("required|integer"))
                .field(Field::boolean("featured"))
                .field(Field::datetime("published_at"))
                .timestamps(),
        )
        .resource(
            Resource::new("users", "Users")
                .field(Field::text("name").rules("required").searchable())
                .field(Field::email("email").rules("required|email").searchable())
                .field(Field::password("password")),
        ),
)
```

Who may use it: a gate named `view-admin`. Without one, the panel opens only in the `local` environment.

```rust
gate::define("view-admin", |user, _| async move { is_admin(user).await });
```

## Fields

| Field | Form | Notes |
|---|---|---|
| `text`, `email`, `number` | inputs | |
| `textarea` | a text area | left off the list |
| `boolean` | a checkbox | stored as 0 or 1 |
| `select(column, &[(value, label)])` | a dropdown | the list shows the label |
| `belongs_to(column, table, display_column)` | a dropdown of rows from another table | the list shows `display_column` |
| `password` | a password input | hashed; a blank value on edit keeps the old one |
| `date`, `datetime` | date pickers | |

Each field takes `.rules("...")` (the usual validation rules), `.label("...")`, `.searchable()` and
`.hide_from_index()`. A resource takes `.timestamps()` and `.per_page(n)`.

## Filters, actions, bulk delete and export

```rust
Resource::new("posts", "Posts")
    .field(Field::image("cover"))                         // uploads to the public disk
    .filter(Filter::select("status", &[("draft", "Draft"), ("live", "Live")]))
    .filter(Filter::boolean("featured"))
    .action("Publish", |ids| async move {
        let n = DB::table("posts").where_in("id", ids).update(json!({ "status": "live" })).await?;
        Ok(format!("{n} published."))
    })
```

Tick rows to delete them or run an action on them. "Export CSV" downloads the list as it's filtered and searched.

## Metrics

```rust
Panel::new()
    .metric("Users", || async { Ok(DB::table("users").count().await?.to_string()) })
    .metric("Revenue today", || async { Ok(format!("£{}", revenue_today().await?)) })
```
