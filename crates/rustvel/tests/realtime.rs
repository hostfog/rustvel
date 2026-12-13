//! WebSockets and broadcasting over a real socket, file uploads, and CORS.

use futures_util::{SinkExt, StreamExt};
use rustvel::prelude::*;
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

async fn sign_in(user: i64) -> Result {
    let session = session();
    session.regenerate();
    session.put("_auth_id", user);
    text("ok")
}

async fn upload(req: Request) -> Result {
    req.validate_with(&[("title", "required"), ("photo", "required|image|mimes:png,jpg|max:10")]).await?;
    let path = req.file("photo").unwrap().store("public", "photos").await?;
    json(json!({ "path": path, "url": storage::disk("public").url(&path) }))
}

async fn echo(ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(|mut socket: Socket| async move {
        while let Some(Ok(WsMessage::Text(text))) = socket.recv().await {
            if socket.send(WsMessage::Text(format!("echo: {text}").into())).await.is_err() {
                break;
            }
        }
    })
}

fn web() {
    route::get(
        "/sign-in/{user}",
        |req: Request| async move { sign_in(req.param("user").unwrap().parse().unwrap()).await },
    );
    route::post("/photos", upload);
    route::get("/echo", echo);
}

fn api() {
    route::get("/ping", || async { "pong" });
}

fn boot() {
    broadcast::channel("orders.{id}", |user, params| user == Some(7) && params["id"] == "42");
    broadcast::presence("rooms.{id}", |user, _| user.map(|id| json!({ "id": id })));
}

fn setup() {
    let base = std::env::temp_dir().join(format!("rustvel-realtime-{}", std::process::id()));
    std::fs::create_dir_all(&base).unwrap();
    std::env::set_var("RUSTVEL_BASE", &base);
    rustvel::core::config::set(rustvel::core::Config::from_sections([
        ("session", "driver = \"memory\""),
        ("cors", "allowed_origins = [\"https://app.example.com\"]\nsupports_credentials = true\nexposed_headers = [\"x-total\"]"),
    ]));
}

async fn next_json(
    ws: &mut (impl StreamExt<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin),
) -> serde_json::Value {
    let msg = tokio::time::timeout(std::time::Duration::from_secs(3), ws.next())
        .await
        .expect("a message in time")
        .unwrap()
        .unwrap();
    serde_json::from_str(msg.to_text().unwrap()).unwrap()
}

#[tokio::test]
async fn websockets_and_channels() {
    setup();
    let router = App::bare().web(web).api(api).boot(boot).broadcasting().into_router();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    // plain WebSocket route
    let (mut echo, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/echo")).await.unwrap();
    echo.send(Message::Text("hi".into())).await.unwrap();
    assert_eq!(echo.next().await.unwrap().unwrap().to_text().unwrap(), "echo: hi");

    // a guest: public channels yes, private no
    let (mut guest, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/broadcasting")).await.unwrap();
    guest.send(Message::Text(json!({"subscribe": "news"}).to_string().into())).await.unwrap();
    assert_eq!(next_json(&mut guest).await["event"], "subscribed");
    guest.send(Message::Text(json!({"subscribe": "private-orders.42"}).to_string().into())).await.unwrap();
    assert_eq!(next_json(&mut guest).await["event"], "subscription_error");

    // user 7, signed in through the session cookie
    let mut owner = connect_as(addr, 7).await;
    owner.send(Message::Text(json!({"subscribe": "private-orders.42"}).to_string().into())).await.unwrap();
    assert_eq!(next_json(&mut owner).await["event"], "subscribed");

    broadcast::to("private-orders.42").send("OrderShipped", json!({"id": 42})).await;
    broadcast::to("news").send("Headline", "Rustvel 1.0").await;
    let got = next_json(&mut owner).await;
    assert_eq!((got["event"].as_str(), got["data"]["id"].as_i64()), (Some("OrderShipped"), Some(42)));
    let got = next_json(&mut guest).await;
    assert_eq!(
        (got["event"].as_str(), got["data"].as_str()),
        (Some("Headline"), Some("Rustvel 1.0")),
        "the guest only gets news"
    );

    // presence: who's here, who comes and goes, and whispers between browsers
    guest.send(Message::Text(json!({"subscribe": "presence-rooms.1"}).to_string().into())).await.unwrap();
    assert_eq!(next_json(&mut guest).await["event"], "subscription_error", "guests aren't members");
    owner.send(Message::Text(json!({"subscribe": "presence-rooms.1"}).to_string().into())).await.unwrap();
    let joined = next_json(&mut owner).await;
    assert_eq!(joined["data"]["members"], json!([{ "id": 7 }]));
    let mut friend = connect_as(addr, 8).await;
    friend.send(Message::Text(json!({"subscribe": "presence-rooms.1"}).to_string().into())).await.unwrap();
    assert_eq!(next_json(&mut friend).await["data"]["members"].as_array().unwrap().len(), 2);
    let added = next_json(&mut owner).await;
    assert_eq!((added["event"].as_str(), &added["data"]), (Some("member_added"), &json!({ "id": 8 })));
    friend
        .send(Message::Text(
            json!({"whisper": "typing", "channel": "presence-rooms.1", "data": {"id": 8}}).to_string().into(),
        ))
        .await
        .unwrap();
    let whisper = next_json(&mut owner).await;
    assert_eq!(whisper["event"], "client-typing");
    assert_eq!(broadcast::members("presence-rooms.1").await.len(), 2);
    drop(friend);
    let removed = next_json(&mut owner).await;
    assert_eq!((removed["event"].as_str(), &removed["data"]), (Some("member_removed"), &json!({ "id": 8 })));
    assert_eq!(broadcast::members("presence-rooms.1").await, [json!({ "id": 7 })]);
}

async fn connect_as(
    addr: std::net::SocketAddr,
    user: i64,
) -> tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>> {
    let res = reqwest_like_get(addr, &format!("/sign-in/{user}")).await;
    let cookie = res
        .split("\r\n")
        .filter(|l| l.to_ascii_lowercase().starts_with("set-cookie: "))
        .filter_map(|l| l[12..].split(';').next())
        .collect::<Vec<_>>()
        .join("; ");
    let mut request = tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(format!(
        "ws://{addr}/broadcasting"
    ))
    .unwrap();
    request.headers_mut().insert("cookie", cookie.parse().unwrap());
    tokio_tungstenite::connect_async(request).await.unwrap().0
}

/// A raw HTTP GET, returning the response head.
async fn reqwest_like_get(addr: std::net::SocketAddr, path: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    stream.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
    let mut out = String::new();
    stream.read_to_string(&mut out).await.unwrap();
    out
}

#[tokio::test]
async fn uploads_and_cors() {
    setup();
    let mut app = TestClient::new(App::bare().web(web).api(api));

    let png = b"\x89PNG fake image";
    let res = app.upload("/photos", &[("title", "Me")], &[("photo", "me.PNG", "image/png", png)]).await.assert_ok();
    let path = res.json()["path"].as_str().unwrap().to_string();
    assert!(path.starts_with("photos/") && path.ends_with(".png"));
    assert_eq!(storage::disk("public").get(&path).await.unwrap(), png);
    app.get(&format!("/storage/{path}")).await.assert_ok();

    app.upload("/photos", &[("title", "Me")], &[("photo", "notes.pdf", "application/pdf", b"%PDF")])
        .await
        .assert_redirect("/");
    app.upload("/photos", &[("title", "Me")], &[("photo", "big.png", "image/png", &vec![0u8; 20 * 1024])])
        .await
        .assert_redirect("/");

    // CORS on /api only, for the allowed site
    let pre = app
        .request(
            "OPTIONS",
            "/api/ping",
            &[
                ("origin", "https://app.example.com"),
                ("access-control-request-method", "GET"),
                ("access-control-request-headers", "x-token"),
            ],
        )
        .await
        .assert_status(204);
    assert_eq!(pre.headers["access-control-allow-origin"], "https://app.example.com");
    assert_eq!(pre.headers["access-control-allow-credentials"], "true");
    assert_eq!(pre.headers["access-control-allow-headers"], "x-token");
    let res = app.request("GET", "/api/ping", &[("origin", "https://app.example.com")]).await.assert_ok();
    assert_eq!(res.headers["access-control-expose-headers"], "x-total");
    let res = app.request("GET", "/api/ping", &[("origin", "https://evil.example")]).await.assert_ok();
    assert!(!res.headers.contains_key("access-control-allow-origin"));
}
