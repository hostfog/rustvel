# Social sign-in

Sign in with GitHub, Google or any OAuth 2 provider.

```toml
# config/services.toml
[github]
client_id = "${GITHUB_CLIENT_ID:}"
client_secret = "${GITHUB_CLIENT_SECRET:}"
redirect = "${APP_URL:http://127.0.0.1:8000}/auth/github/callback"
```

```rust
// routes/web.rs
route::get("/auth/{provider}/redirect", |req: Request| async move {
    social::driver(req.param("provider").unwrap_or(""))?.redirect()
});

route::get("/auth/{provider}/callback", |req: Request| async move {
    let social = social::driver(req.param("provider").unwrap_or(""))?.user(&req).await?;
    let email = social.email.clone().ok_or_else(|| Error::new(422, "Your account has no email address."))?;
    let user = User::first_or_create(json_value!({ "email": email, "name": social.name })).await?;
    auth::login(&user);
    redirect("/dashboard")
});
```

A provider that isn't configured is a 404, so the `{provider}` route can't be pointed anywhere else.

## What you get

`SocialUser` has `id`, `name`, `nickname`, `email`, `avatar`, `token`, `refresh_token`, `expires_in`, and the
whole profile in `raw`. For GitHub accounts with a private email, the primary verified address is fetched.

## Options

```rust
social::driver("google")?.scopes(&["openid", "email"]).with(&[("prompt", "select_account")]).redirect()
social::driver("github")?.stateless().user(&req).await?      // no session state check, for APIs
social::driver("github")?.user_from_token(&token).await?     // a token from a mobile app
```

## Other providers

Give the URLs and which profile fields to read:

```toml
[gitlab]
client_id = "..."
client_secret = "..."
redirect = "https://example.com/auth/gitlab/callback"
authorize_url = "https://gitlab.com/oauth/authorize"
token_url = "https://gitlab.com/oauth/token"
user_url = "https://gitlab.com/api/v4/user"
scopes = "read_user"
nickname_field = "username"
avatar_field = "avatar_url"
```

## Built-in providers

`github`, `google`, `facebook`, `x` (or `twitter`), `linkedin`, `microsoft`, `gitlab`, `bitbucket` and `slack` need
only `client_id`, `client_secret` and `redirect`. X uses PKCE and sends the client secret in the header, as it
requires; any provider can use PKCE with `pkce = "true"` in its config, or `.with_pkce()`.
