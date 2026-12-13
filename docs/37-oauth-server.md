# OAuth server

Let other apps sign in with your users' accounts and call your API.

```rust
App::new().web(routes::web).api(routes::api).oauth()

// at boot: the scopes clients may ask for, and what users are told about each
oauth::scopes(&[("posts:read", "Read your posts"), ("posts:write", "Write posts for you")]);

// routes/api.rs
route::get("/me", me).middleware(oauth::guard()).middleware(oauth::needs("posts:read"));
```

Add `Box::new(oauth::OAuthTables)` to your migrations.

## Clients

```sh
cargo run -- oauth:client "Partner site" https://partner.example.com/callback
cargo run -- oauth:client "Phone app" app://callback --public
```

A confidential client gets a secret, shown once. Public clients (phone and single-page apps, which can't keep a
secret) must use PKCE. In code: `oauth::create_client(name, redirect, confidential, owner)`.

## The flow

1. The other app sends the user to `GET /oauth/authorize?response_type=code&client_id=...&redirect_uri=...&scope=...&state=...`
   (with `code_challenge` and `code_challenge_method=S256` for PKCE).
2. The user signs in if needed and sees what the app is asking for. A `views/oauth/authorize.html` of your own
   replaces the built-in page; its Authorize and Cancel forms must send `<input type="hidden" name="request"
   value="{{ request }}">`, which ties the answer to the page the user saw.
3. They approve, and go back to the app with `?code=...&state=...`.
4. The app trades the code at `POST /oauth/token` (`grant_type=authorization_code`) for an access token and a
   refresh token.

| Grant | For |
|---|---|
| `authorization_code` | apps acting for a user (with PKCE for public clients) |
| `refresh_token` | a new token when the old one expires; the old pair stops working |
| `client_credentials` | machine-to-machine calls with no user |

`POST /oauth/revoke` revokes a token. Tokens last `oauth.token_minutes` (60) and refresh tokens
`oauth.refresh_days` (30); they're stored hashed. `oauth:purge` deletes old ones.

## In handlers

```rust
auth::id()                         // the user the token is for (None for client credentials)
oauth::client_id()              // the app calling
oauth::token_can("posts:write") // whether the token has a scope
oauth::revoke_client_for(user_id, client_id).await?;   // "disconnect this app"
```
