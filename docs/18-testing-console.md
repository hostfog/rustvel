# Testing and the console

## Feature tests

```rust
use rustvel::prelude::*;

#[tokio::test]
async fn guests_cannot_see_the_dashboard() {
    rustvel::core::config::set(rustvel::core::Config::from_sections([("session", "driver = \"memory\"")]));
    rustvel::db::connect("sqlite::memory:").await.unwrap();
    rustvel::db::migrate::fresh(&blog::database::migrations::all()).await.unwrap();

    let mut app = TestClient::new(blog::app());
    app.get("/dashboard").await.assert_redirect("/login");
    app.post("/register", &[("name", "Ann"), ("email", "ann@example.com"), ("password", "password1"), ("password_confirmation", "password1")])
        .await
        .assert_redirect("/dashboard");
    app.get("/dashboard").await.assert_ok().assert_see("Welcome, Ann");
}
```

The client keeps cookies (so the session) between requests and skips CSRF checks. Requests: `get`, `post`, `put`, `patch`, `delete`, `json(method, uri, &body)`, plus `with_header`. Assertions: `assert_status`, `assert_ok`, `assert_not_found`, `assert_redirect`, `assert_see`, `assert_dont_see`, `assert_json("data.0.title", json_value!("Hi"))`, `assert_invalid(&["email"])`.

Use the `array` mailer and `mail::sent()` to check mail, and the `sync` queue driver to run jobs inline.

`rustvel make:test PostTest` writes a test file.

## Console commands

Built in: `serve`, `route:list`, `key:generate`, `about`, `migrate*`, `db:seed`, `db:wipe`, `queue:*`, `schedule:*`, `down`, `up`. Add your own:

```rust
App::new()
    .command("report:send", "Email the weekly report", |args| async move {
        let to = args.first().cloned().unwrap_or_else(|| "team@example.com".into());
        send_report(&to).await.map_err(std::io::Error::other)
    })
```

```sh
rustvel report:send boss@example.com
```

## Fakes

Record instead of sending, then assert:

```rust
mail::fake();
queue::fake();
event::fake();

// ... run the code ...

mail::assert_sent_to("ann@example.com");
mail::assert_sent(|m| m.subject == "Welcome");
mail::assert_nothing_sent();
queue::assert_pushed::<SendInvoice>();
assert_eq!(queue::pushed::<SendInvoice>()[0].order_id, 7);
event::assert_dispatched::<OrderPlaced>();
event::assert_not_dispatched::<OrderCancelled>();
```

## Acting as a user, and the database

```rust
let mut app = TestClient::new(app()).acting_as(&user);
app.post("/posts", &[("title", "Hi")]).await.assert_redirect("/posts/1");

assert_database_has("posts", json!({ "title": "Hi", "user_id": user.id })).await;
assert_database_missing("posts", json!({ "title": "Draft" })).await;
assert_database_count("posts", 1).await;
```

## More generators

| Command | Writes |
|---|---|
| `make:event OrderShipped` | `src/events/order_shipped.rs` |
| `make:listener SendShipmentNotice --event OrderShipped` | `src/listeners/send_shipment_notice.rs` |
| `make:policy PostPolicy` | `src/policies/post_policy.rs` |
| `make:notification InvoicePaid` | `src/notifications/invoice_paid.rs` |
| `make:command send:report` | `src/commands/send_report.rs` |
| `make:factory PostFactory` | `database/factories/post_factory.rs` |
| `make:component Alert` | `views/components/alert.html` |

A new folder is added to `src/lib.rs` for you.

## More app commands

| Command | Does |
|---|---|
| `cache:clear` | empties the cache |
| `config:show [app]` | prints the config (secrets masked) |
| `env` | names the environment |
| `queue:clear [--queue x]`, `queue:size` | empties or counts a queue |
| `queue:batches` | job batches and their progress |
| `search:import [table]` | sends searchable models to the search engine |

## Browser tests

A real, headless Chrome clicks through the app. Add `rustvel-browser` under
`[dev-dependencies]`; Chrome or Chromium must be installed (`RUSTVEL_CHROME` points at it if it isn't found).

```rust
use rustvel::prelude::*;
use rustvel_browser::Browser;

#[tokio::test(flavor = "multi_thread")]
async fn signing_in() {
    let server = TestServer::start(app()).await;
    let browser = Browser::launch().await.unwrap();
    let page = browser.visit(&server.url("/login")).await.unwrap();

    page.type_into("input[name=email]", "ann@example.com").await.unwrap();
    page.type_into("input[name=password]", "password1").await.unwrap();
    page.click("button[type=submit]").await.unwrap();

    page.assert_path("/dashboard").await;
    page.assert_see("Welcome, Ann").await;
    page.screenshot("tests/screenshots/dashboard.png").await.unwrap();
}
```

Pages also have `click_link("Sign out")`, `check`, `select`, `submit`, `text`, `value`, `wait_for(selector)`,
`wait_for_text`, `wait_until(js)`, `script(js)`, `resize(390, 844)` for phone sizes, and `assert_dont_see`.

## All the generators

| Command | Writes |
|---|---|
| `make:rule Uppercase` | a validation rule |
| `make:observer PostObserver` | model events, in their own file |
| `make:channel Orders` | who may listen on a private channel |
| `make:enum Status` | an enum stored as text |
| `make:exception PaymentFailed` | an error type |
| `make:view posts.show` | a view |
| `make:config billing` | a config file |
| `make:cast Lowercase` | a cast for a model field |
| `make:scope Active` | a query scope |
| `make:trait Publishable`, `make:class PriceCalculator` | plain Rust |
| `make:feature NewCheckout` | a feature flag |
| `make:live Counter` | a live component and its view |
| `make:page Posts/Index` | a React (`.tsx`) or Vue page (in those kits) |

Plus `controller`, `model`, `migration`, `request`, `middleware`, `job`, `mail`, `seeder`, `test`, `resource`,
`event`, `listener`, `policy`, `notification`, `command`, `factory` and `component`: 31 in all.

## Docker

```sh
rustvel docker:install --with postgres,redis,mailpit     # or mysql, meilisearch, minio
rustvel docker up -d
rustvel docker cargo test        # runs in the app container
rustvel docker shell
rustvel docker down
```

It writes `docker-compose.yml` (the app, built and run from your code, and the services), a production
`Dockerfile` and `.dockerignore`, and prints the `.env` lines that point the app at the containers.
