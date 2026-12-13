# Feature flags

Turn features on for some users, roll them out slowly, switch them off without deploying.

```rust
// at boot
feature::define("new-checkout", |user| async move { user.is_some_and(|id| id % 10 == 0) });   // 10% of users
feature::define("dark-mode", |_| async { true });
feature::define_value("button-colour", |_| async { json!("orange") });

// anywhere
if feature::active("new-checkout").await? { ... }
let colour = feature::value("button-colour").await?;
```

A flag's first answer for each user is stored, so it doesn't flip between visits. Add
`Box::new(feature::FeaturesTable)` to your migrations, or set `feature.store = "array"` to keep answers in memory.

## Other scopes and switching by hand

```rust
feature::for_user(7).activate("beta-reports").await?;
feature::for_scope("team:5").activate_with("plan", json!("pro")).await?;
feature::for_user(7).forget("beta-reports").await?;     // work it out again next time

feature::activate_for_everyone("new-checkout").await?;
feature::deactivate_for_everyone("new-checkout").await?;
feature::purge("new-checkout").await?;                   // forget every stored answer
```

## Routes and views

```rust
route::get("/checkout/new", new_checkout).middleware(feature::ensure("new-checkout"));    // 404 when off
```

```html
@feature("dark-mode") <link rel="stylesheet" href="/css/dark.css"> @endfeature
```

`rustvel make:feature NewCheckout` writes one.
