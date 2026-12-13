# Sessions, cookies and CSRF

## Sessions

Routes added with `App::web` have a session:

```rust
session().put("cart", &items);
let cart: Vec<Item> = session().get("cart").unwrap_or_default();
session().has("cart");
session().forget("cart");
let once: Option<String> = session().pull("notice");
session().flash("status", "Saved.");   // for the next request only
session().regenerate();                // new id, same data (do it on sign-in)
session().invalidate();                // empty, new id and token (do it on sign-out)
```

`config/session.toml`:

```toml
driver = "file"     # file (storage/framework/sessions), redis, cookie (encrypted, 4 KB max) or memory
lifetime = 120      # minutes
cookie = "blog_session"
secure = true       # on by default when APP_ENV=production
```

The session cookie holds only the encrypted session id (or, with the cookie driver, the encrypted data).

## Cookies

```rust
cookie::queue(Cookie::new("theme", "dark").forever());
cookie::queue(Cookie::new("cart", id).minutes(30).encrypted());
cookie::forget("theme");

req.cookie("theme");
req.encrypted_cookie("cart");    // None if the browser changed it
```

Cookies are HttpOnly and SameSite=Lax unless you say otherwise (`readable_by_scripts()`, `same_site("Strict")`, `secure(true)`, `domain(...)`, `path(...)`).

## CSRF protection

Every POST, PUT, PATCH and DELETE to a web route must carry the session's token, or it gets a 419 "Page Expired":

```html
<form method="post" action="/posts">
  {{ csrf_field() }}
  ...
</form>
```

JavaScript can send the `X-CSRF-TOKEN` header (from `<meta name="csrf-token">`) or `X-XSRF-TOKEN` (from the `XSRF-TOKEN` cookie, which axios does by itself).

Paths that must accept posts from elsewhere (payment webhooks) go in `session.csrf_except = ["/webhooks/*"]`. API routes have no session and no CSRF check: they use tokens.
