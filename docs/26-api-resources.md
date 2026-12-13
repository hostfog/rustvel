# API resources

A resource decides what a model looks like as JSON, so API responses stay the same however the model changes.

```sh
rustvel make:resource PostResource
```

```rust
pub struct PostResource;

impl Resource for PostResource {
    type Item = Post;

    fn to_json(post: &Post) -> Value {
        json_value!({
            "id": post.id,
            "title": post.title,
            "author": post.user_id,
            "published": post.published_at.map(|d| d.date()),
        })
    }
}
```

```rust
PostResource::make(&post)              // {"data": {...}}
PostResource::collection(&posts)       // {"data": [...]}
PostResource::paginated(&page)         // {"data": [...], "meta": {"current_page", "last_page", "per_page", "total", "from", "to"}}
```

To include related models, load them first (see eager loading) and build the JSON in the handler, or give the resource a struct that holds both.
