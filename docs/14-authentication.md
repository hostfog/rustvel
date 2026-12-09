# Authentication

The starter app comes with sign-in, registration, sign-out, password reset and API tokens, built on the functions below. They work with any model that has `email` and `password` (a bcrypt hash).

## Signing in

```rust
match auth::attempt::<User>(&email, &password).await? {
    Some(user) => auth::redirect_intended("/dashboard"),
    None => Err(Error::invalid("email", __("auth.failed", &[]))),
}
```

`attempt` checks the password, gives the session a new id (so an id stolen earlier is useless) and remembers the user.

```rust
auth::login(&user);          // sign in without a password check (after registering)
auth::logout();              // empties the session
auth::check();               // bool
auth::id();                  // Option<i64>
let user: Option<User> = auth::user().await?;
auth::validate(&user, "password");   // bool, without signing in
```

## Remember me

```rust
if input.remember.unwrap_or(false) {
    auth::remember(&user).await?;          // signed in for five years, even after the session ends
}
auth::logout_everywhere().await?;          // signs out and invalidates the cookie on every device
```

Needs a `remember_token` column (`t.remember_token()`). Only a hash of the token is stored.

## Email verification

The starter sends a link when someone registers, and puts the dashboard behind `auth::ensure_verified`:

```rust
let link = auth::verification_url(user.id, &user.email);        // signed, valid for 60 minutes
mail::to(&user.email).send(&VerifyEmailMail { link }).await?;

route::get("/email/verify/{id}/{hash}", verify).middleware(signed).name("verification.verify");
route::middleware(auth::ensure_verified).group(|| { ... });    // unverified users go to verification.notice

auth::verify_email(id, hash).await?;       // sets email_verified_at if the hash matches the address
auth::verified().await?;
```

Needs an `email_verified_at` column.

## Two-factor sign in

An authenticator app's six digits after the password, with recovery codes for a lost phone. The React kit has
the pages; the calls are in [the starter kits](react.html#two-factor-sign-in). `auth::check_credentials` checks a
password without signing in, for logins with another step.

## Passwords

```rust
let hashed = hash::make("secret")?;      // bcrypt, cost from hashing.rounds (12)
hash::check("secret", &hashed);
hash::needs_rehash(&hashed);
```

## Protecting routes

```rust
route::middleware(auth::authenticate).group(|| { /* signed in only */ });
route::middleware(auth::guest_only).group(|| { /* sign-in and register pages */ });
```

A guest sent to sign in comes back to the page they asked for after `redirect_intended`.

## Password reset

```rust
let token = auth::passwords::create_token(&email).await?;     // mail a link with it
auth::passwords::check(&email, &token).await?;
auth::passwords::reset::<User>(&email, &token, &new_password).await?;   // true if it worked
```

Tokens are stored hashed and last `auth.reset_minutes` (60). The starter's forgot-password page answers the same whether or not the email has an account.

## API tokens

```rust
let token = auth::create_token(user.id, "iPhone").await?;   // "12|N3kq...": show it once
auth::revoke_tokens(user.id).await?;
```

```rust
route::middleware(auth::token).group(|| {
    route::get("/user", api::user);      // auth::user() works here too
});
```

Clients send `Authorization: Bearer 12|N3kq...`. Only a SHA-256 hash of the token is stored.

## Rate limiting sign-in

```rust
route::post("/login", login).middleware(throttle(5, 1));
```
