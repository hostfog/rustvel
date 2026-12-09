# Database and query builder

`config/database.toml`:

```toml
url = "${DATABASE_URL:sqlite://database/database.sqlite}"
max_connections = 10
```

| Database | URL |
|---|---|
| SQLite | `sqlite://database/database.sqlite` (made if missing), `sqlite::memory:` |
| Postgres | `postgres://user:password@localhost/blog` |
| MySQL / MariaDB | `mysql://user:password@localhost/blog` |

Rustvel's test suite runs the same database tests on all three.

## Queries

```rust
let users = DB::table("users").where_("active", true).order_by("name", "asc").get().await?;   // Vec<Row>
let user = DB::table("users").where_("email", email).first().await?;                           // Option<Row>
let names = DB::table("users").pluck("name").await?;
let count = DB::table("orders").where_op("total", ">", 100).count().await?;
let sum = DB::table("orders").sum("total").await?;
let exists = DB::table("users").where_("email", email).exists().await?;
```

A `Row` is a JSON map. Read rows into your own types with `.cast::<MyType>()`, or use models.

### Where clauses

```rust
.where_("status", "open")                        // = ; a None value means IS NULL
.where_op("votes", ">=", 100)                    // =, !=, <>, <, >, <=, >=, like, not like, ilike
.or_where("role", "admin")
.where_in("id", [1, 2, 3]) / .where_not_in(...)
.where_null("deleted_at") / .where_not_null(...)
.where_between("price", 10, 20)
.where_column("updated_at", ">", "created_at")
.where_group(|q| q.where_("a", 1).or_where("b", 2))   // (a = 1 OR b = 2)
.where_raw("lower(email) = ?", &[email.into()])
.when(only_open, |q| q.where_("status", "open"))
```

### Joins, grouping, ordering, limits

```rust
DB::table("posts")
    .select(&["posts.title", "users.name"])
    .join("users", "users.id", "=", "posts.user_id")
    .left_join("images", "images.post_id", "=", "posts.id")
    .group_by(&["users.name"]).having("count(*)", ">", 5)
    .latest("posts.id")             // order_by(.., "desc"); oldest(), in_random_order()
    .limit(10).offset(20)           // take(), skip(), for_page(page, per_page)
    .get().await?;
```

### Pagination and chunks

```rust
let page = DB::table("posts").latest("id").paginate(15, page_number).await?;
// page.data, page.total, page.per_page, page.current_page, page.last_page, page.from, page.to
json(page)

DB::table("users").order_by("id", "asc").chunk(500, |rows| { /* ... */ Ok(()) }).await?;
```

### Writing

```rust
DB::table("users").insert(json_value!({ "name": "Ann", "email": "ann@example.com" })).await?;
let id = DB::table("users").insert_get_id(&new_user).await?;
DB::table("users").insert_many(rows).await?;
DB::table("users").where_("id", 1).update(json_value!({ "name": "Annie" })).await?;
DB::table("posts").where_("id", 1).increment("views", 1).await?;
DB::table("sessions").where_op("last_seen", "<", cutoff).delete().await?;
```

### Raw SQL and transactions

```rust
let rows = DB::select("SELECT * FROM users WHERE votes > ?", &[100.into()]).await?;
DB::statement("UPDATE users SET votes = 0 WHERE id = ?", &[id.into()]).await?;

DB::transaction(|| async {
    Account::query().where_("id", from).decrement("balance", amount).await?;
    Account::query().where_("id", to).increment("balance", amount).await?;
    Ok(())
}).await?;
```

Write `?` for values on every database; Rustvel numbers them for Postgres. Inside `transaction`, every query (models too) uses the transaction; an `Err` rolls it all back.

Values are always sent separately from the SQL. Column names are quoted, and odd characters are removed from them, but don't build column names from user input: check them against a list.

## Types across databases

Dates and times are stored as text (`2026-11-30 18:55:00`, UTC) and JSON as text, so the same code works everywhere; text dates sort and compare correctly. Booleans read as `bool` whatever the database stores. Keep money in whole pence or cents.
