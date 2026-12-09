# Search

Full-text search for models: the database for small apps, Meilisearch for larger ones.

```toml
# config/search.toml
driver = "database"        # or meilisearch

[meilisearch]
host = "http://127.0.0.1:7700"
key = ""
```

```rust
impl Searchable for Post {
    fn searchable_columns() -> &'static [&'static str] { &["title", "body"] }
    fn filterable() -> &'static [&'static str] { &["user_id"] }
}

let posts = search::search::<Post>("rust axum").where_("user_id", 7).paginate(15, page).await?;
let first = search::search::<Post>("hello").first().await?;
```

The database driver finds rows where every word appears in at least one searchable column. Nothing to index.

## Keeping Meilisearch up to date

```rust
search::index(&post).await?;        // after saving
search::remove(&post).await?;       // after deleting
search::import::<Post>().await?;    // everything, 500 rows at a time
search::flush::<Post>().await?;     // empty the index
```

Call `index` and `remove` from the model's events to keep it in step automatically. Register models at boot
(`search::register::<Post>()`) and `rustvel search:import` imports them all.

Results keep Meilisearch's relevance order and are loaded from your database, so they're always current.
`to_searchable()` picks what's sent (the key and searchable columns by default) and `should_be_searchable()`
leaves rows out, such as drafts.

## Algolia and Typesense

```toml
driver = "algolia"

[algolia]
id = "${ALGOLIA_APP_ID:}"
secret = "${ALGOLIA_SECRET:}"
```

```toml
driver = "typesense"

[typesense]
host = "${TYPESENSE_HOST:http://127.0.0.1:8108}"
key = "${TYPESENSE_API_KEY:}"
```

Everything else is the same as with Meilisearch: `import`, `index`, `remove`, `flush` and `search`.
