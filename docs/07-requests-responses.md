# Requests and responses

## Reading the request

```rust
pub async fn search(req: Request) -> Result {
    req.method();                 // &Method
    req.path();                   // "/search"
    req.param("post");            // route parameter
    req.query("page");            // ?page=2
    req.input("q");               // form or JSON body, then the query string
    req.has("q");
    req.all();                    // every input value as a JSON map; tags[]=a&tags[]=b is a list
    req.only(&["q", "sort"]);
    req.json::<Filters>()?;       // the JSON body as a type (422 if it doesn't fit)
    req.form::<Filters>()?;
    req.header("user-agent");
    req.cookie("theme");
    req.encrypted_cookie("cart");
    req.ip();
    req.model::<Post>().await?;   // the post named in /posts/{post}, or a 404 (route model binding)
    req.wants_json();
    text("...")
}
```

## Responses

Handlers return `Result`, which is `std::result::Result<Response, Error>`. The helpers all return one:

```rust
text("Hello")
html("<h1>Hi</h1>")
json(&post)                       // any Serialize
json(json_value!({ "ok": true }))
view("posts.show", context! { post })
redirect("/posts")
redirect(route("posts.show", 1))
back()                            // to the Referer
status(204)
```

Chain extras on any of them:

```rust
redirect("/posts").with("status", "Saved.")      // flash for the next request
back().with_errors(&[("email", "Taken.")])
json(&data).with_header("x-total", "42").with_status(201)
text("ok").with_cookie(Cookie::new("seen", "1").forever())
```

## Errors

```rust
abort!(404);                                   // stops the handler
abort!(403, "That isn't your post.");
abort_if!(post.user_id != me, 403);
return Err(abort(404));                        // the function form
Err(Error::invalid("email", "That email is taken."))   // a validation error by hand
```

Any other error converts with `?` and becomes a 500. With `app.debug` on, the page shows the details. `find_or_fail` and `first_or_fail` become 404s. Clients asking for JSON get `{"message": "..."}` instead of an HTML page.
