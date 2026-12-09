//! Sessions and broadcasting through Redis. Runs only with `RUSTVEL_TEST_REDIS_URL` set.

use futures_util::{SinkExt, StreamExt};
use rustvel::prelude::*;
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

async fn count() -> Result {
    let n: i64 = session().get("n").unwrap_or(0) + 1;
    session().put("n", n);
    text(n.to_string())
}

fn web() {
    route::get("/count", count);
}

#[tokio::test]
async fn sessions_and_broadcasting_on_redis() {
    let Ok(url) = std::env::var("RUSTVEL_TEST_REDIS_URL") else { return };
    rustvel::core::config::set(rustvel::core::Config::from_sections([
        ("session", "driver = \"redis\""),
        ("broadcasting", "driver = \"redis\""),
        ("redis", &format!("url = \"{url}\"\nprefix = \"rt{}:\"", std::process::id())),
    ]));

    let mut app = TestClient::new(App::bare().web(web));
    assert_eq!(app.get("/count").await.body, "1");
    assert_eq!(app.get("/count").await.body, "2");

    let router = App::bare().web(web).broadcasting().into_router();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/broadcasting")).await.unwrap();
    ws.send(Message::Text(json!({"subscribe": "news"}).to_string().into())).await.unwrap();
    ws.next().await.unwrap().unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await; // the relay subscribes to Redis

    broadcast::to("news").send("Headline", "via redis").await;
    let msg = tokio::time::timeout(std::time::Duration::from_secs(3), ws.next()).await.unwrap().unwrap().unwrap();
    let got: serde_json::Value = serde_json::from_str(msg.to_text().unwrap()).unwrap();
    assert_eq!(got["data"], "via redis");
}
