# WebSockets and broadcasting

## Broadcasting events

Turn on the endpoint browsers connect to:

```rust
App::new().web(routes::web).broadcasting()     // a WebSocket at /broadcasting
```

Send events from anywhere: a controller, a job, a listener:

```rust
broadcast::to("news").send("Headline", json_value!({ "title": "Rustvel 1.0" })).await;
broadcast::to("private-orders.42").send("OrderShipped", &order).await;
```

In the browser:

```js
const ws = new WebSocket(`${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/broadcasting`);
ws.onopen = () => {
  ws.send(JSON.stringify({ subscribe: "news" }));
  ws.send(JSON.stringify({ subscribe: "private-orders.42" }));
};
ws.onmessage = (message) => {
  const { channel, event, data } = JSON.parse(message.data);
  // event "subscribed" or "subscription_error" answers each subscribe
};
```

Send `{"unsubscribe": "news"}` to stop, and `{"ping": true}` to keep the connection alive through proxies.

## Private channels

Channels starting `private-` need a rule, set at start in `routes/console.rs`:

```rust
broadcast::channel("orders.{id}", |user, params| {
    // user: the signed-in user's id (from the session), or None
    user.is_some() && owner_of(params["id"].as_str()) == user
});
```

The rule runs when the browser subscribes. A channel with no matching rule is refused.

## Several servers

With `broadcasting.driver = "redis"`, events go through Redis and reach sockets on every server.

## Your own WebSocket routes

```rust
route::get("/chat", chat);

pub async fn chat(ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(|mut socket: Socket| async move {
        while let Some(Ok(WsMessage::Text(text))) = socket.recv().await {
            if socket.send(WsMessage::Text(format!("you said: {text}").into())).await.is_err() {
                break;
            }
        }
    })
}
```

Behind nginx, pass the upgrade on:

```nginx
location /broadcasting {
    proxy_pass http://127.0.0.1:8000;
    proxy_http_version 1.1;
    proxy_set_header Upgrade $http_upgrade;
    proxy_set_header Connection "upgrade";
}
```

## Presence channels

Presence channels know who's on them. The rule returns what other people see about a member, or `None` to say no:

```rust
broadcast::presence("rooms.{id}", |user, params| {
    user.map(|id| json!({ "id": id, "name": name_of(id) }))
});
let here = broadcast::members("presence-rooms.1").await;
```

Joining gets the list of members; others get `member_added` and `member_removed`. Several tabs count once.

## The browser client

`public/js/rustvel-channels.js` comes with new apps. It reconnects by itself and joins its channels again.

```html
<script src="/js/rustvel-channels.js"></script>
<script>
  const channels = new Channels();
  channels.channel("news").listen("Headline", (data) => console.log(data));
  channels.private("orders.42").listen("OrderShipped", (order) => console.log(order));

  const room = channels.join("rooms.1")
    .here((people) => console.log("here:", people))
    .joining((person) => console.log("joined:", person))
    .leaving((person) => console.log("left:", person))
    .listenForWhisper("typing", (who) => console.log(who, "is typing"));
  room.whisper("typing", { name: "Param" });
</script>
```

Whispers go from browser to browser on private and presence channels without passing through your code.
