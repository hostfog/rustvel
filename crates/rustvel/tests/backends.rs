//! The framework's own tables on a real server: `RUSTVEL_TEST_DATABASE_URL=postgres://... cargo test --test backends`.

use rustvel::prelude::*;
use serde_json::json;

struct Users;

impl Migration for Users {
    fn name(&self) -> &'static str {
        "0001_backends_users"
    }
    fn up(&self, s: &mut Schema) {
        s.create("users", |t| {
            t.id();
            t.string("email", 200);
        });
    }
    fn down(&self, s: &mut Schema) {
        s.drop_if_exists("users");
    }
}

#[derive(Serialize, Deserialize)]
struct Ping;

impl Job for Ping {
    const NAME: &'static str = "ping";
    async fn handle(self) -> JobResult {
        Ok(())
    }
}

#[tokio::test]
async fn framework_tables() {
    let Ok(url) = std::env::var("RUSTVEL_TEST_DATABASE_URL") else { return };
    rustvel::core::config::set(rustvel::core::Config::from_sections([("queue", "driver = \"database\"")]));
    rustvel::db::connect(&url).await.unwrap();
    let all: Vec<Box<dyn Migration>> = vec![
        Box::new(Users),
        Box::new(queue::JobsTables),
        Box::new(mail::NotificationsTable),
        Box::new(billing::SubscriptionsTable),
        Box::new(billing::paddle::PaddleSubscriptionsTable),
        Box::new(feature::FeaturesTable),
        Box::new(oauth::OAuthTables),
    ];
    rustvel::db::migrate::fresh(&all).await.unwrap();

    // feature flags: stored answers, upserted
    feature::define("beta", |user| async move { user == Some(1) });
    assert!(feature::for_user(1).active("beta").await.unwrap());
    feature::for_user(1).deactivate("beta").await.unwrap();
    assert!(!feature::for_user(1).active("beta").await.unwrap());

    // batches count down
    queue::register::<Ping>();
    let id = Batch::new("pings").add(Ping).add(Ping).dispatch().await.unwrap();
    while queue::work_once("default").await.unwrap() != queue::Outcome::Empty {}
    let batch = queue::batch(id).await.unwrap().unwrap();
    assert_eq!((batch.pending, batch.finished), (0, true));

    // OAuth: string keys, booleans, dates
    let (client, secret) = oauth::create_client("App", "https://a.test/cb", true, None).await.unwrap();
    assert!(secret.is_some());
    DB::table("oauth_access_tokens")
        .insert(json!({ "id": "abc", "client_id": client, "user_id": null, "scopes": "[]", "revoked": false,
                        "created_at": rustvel::core::time::now(), "expires_at": rustvel::core::time::now() }))
        .await
        .unwrap();
    assert_eq!(DB::table("oauth_access_tokens").where_("revoked", false).count().await.unwrap(), 1);

    rustvel::db::migrate::fresh(&[]).await.ok();
}
