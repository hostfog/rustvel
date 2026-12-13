# Middleware

Middleware is an async function that takes the request and `Next`:

```rust
use rustvel::prelude::*;

pub async fn ensure_admin(req: HttpRequest, next: Next) -> Result {
    let user: Option<User> = auth::user().await?;
    if !user.is_some_and(|u| u.is_admin) {
        abort!(403);
    }
    Ok(next.run(req).await)
}
```

Attach it to one route or a group:

```rust
route::get("/admin", admin::index).middleware(ensure_admin);
route::middleware(auth::authenticate).group(|| { /* ... */ });
```

Outer groups run first. `rustvel make:middleware EnsureAdmin` writes a new one.

## Changing the response

```rust
pub async fn no_cache(req: HttpRequest, next: Next) -> Response {
    let mut res = next.run(req).await;
    res.headers_mut().insert("cache-control", "no-store".parse().unwrap());
    res
}
```

## Built in

| Middleware | What it does |
|---|---|
| `auth::authenticate` | Signed-in users only; others go to the `login` route (or get 401 for JSON) |
| `auth::guest_only` | Visitors not signed in only (sign-in and register pages) |
| `auth::token` | API routes: `Authorization: Bearer <token>` |
| `throttle(60, 1)` | 60 requests a minute per user or IP, per route; 429 after |

Every request also passes through method spoofing, the request log and maintenance mode. Web routes add sessions and CSRF protection.
