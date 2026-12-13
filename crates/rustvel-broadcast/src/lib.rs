//! WebSockets and broadcasting: send events to browsers as they happen.
//!
//! ```ignore
//! // at boot: who may listen to private channels
//! broadcast::channel("orders.{id}", |user, params| {
//!     user.is_some_and(|u| params.get("id").is_some_and(|id| owns_order(u, id)))
//! });
//!
//! // anywhere in the app
//! // `private-` makes the rule above apply; a name without it is a public channel anyone may join
//! broadcast::to("private-orders.42").send("OrderShipped", json!({ "id": 42 })).await;
//! ```
//!
//! In the browser (the app serves the endpoint with `App::broadcasting()` at `/broadcasting`), with
//! `public/js/rustvel-channels.js` from the starter:
//!
//! ```js
//! const channels = new Channels();
//! channels.private("orders.42").listen("OrderShipped", (order) => console.log(order));
//! channels.join("rooms.1")
//!     .here((people) => show(people))
//!     .joining((person) => add(person))
//!     .leaving((person) => remove(person))
//!     .listenForWhisper("typing", (who) => showTyping(who));
//! ```
//!
//! Channels starting `private-` need permission from a [`channel`] rule; others are open to anyone.
//!
//! Presence channels (`presence-...`) also know who's there. Their rule returns what others see about a member, or
//! `None` to refuse:
//!
//! ```ignore
//! broadcast::presence("rooms.{id}", |user, _params| user.map(|id| json!({ "id": id, "name": name_of(id) })));
//! ```
//!
//! On private and presence channels, browsers can "whisper" to each other (`client-typing` and the like) without a
//! round trip through your code.
//! `config/broadcasting.toml`: `driver = "memory"` (one server) or `"redis"` (every server running the app).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::sync::broadcast as bus;

pub use axum::extract::ws::{Message as WsMessage, WebSocket as Socket, WebSocketUpgrade};

type Rule = Arc<dyn Fn(Option<i64>, &HashMap<String, String>) -> bool + Send + Sync>;
type PresenceRule = Arc<dyn Fn(Option<i64>, &HashMap<String, String>) -> Option<Value> + Send + Sync>;

static RULES: RwLock<Vec<(String, Rule)>> = RwLock::new(Vec::new());
static PRESENCE_RULES: RwLock<Vec<(String, PresenceRule)>> = RwLock::new(Vec::new());

/// Who's on each presence channel in this process, by socket: `channel → socket → member`.
static MEMBERS: Mutex<Option<HashMap<String, HashMap<u64, Value>>>> = Mutex::new(None);

/// Every message published in this process goes through one bus; each socket keeps the channels it wants.
fn local() -> &'static bus::Sender<Arc<Envelope>> {
    static BUS: OnceLock<bus::Sender<Arc<Envelope>>> = OnceLock::new();
    BUS.get_or_init(|| bus::channel(1024).0)
}

#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct Envelope {
    pub channel: String,
    pub event: String,
    pub data: Value,
    /// A socket that shouldn't get this one: the sender of a whisper, a member joining.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub except: Option<String>,
}

/// Who may join private channels matching `pattern` (`orders.{id}`). The rule gets the signed-in user's id, if
/// any, and the pattern's parameters.
pub fn channel<F>(pattern: &str, rule: F)
where
    F: Fn(Option<i64>, &HashMap<String, String>) -> bool + Send + Sync + 'static,
{
    RULES.write().unwrap_or_else(|e| e.into_inner()).push((pattern.to_string(), Arc::new(rule)));
}

/// Who may join presence channels matching `pattern`, and what the others see about them.
pub fn presence<F>(pattern: &str, rule: F)
where
    F: Fn(Option<i64>, &HashMap<String, String>) -> Option<Value> + Send + Sync + 'static,
{
    PRESENCE_RULES.write().unwrap_or_else(|e| e.into_inner()).push((pattern.to_string(), Arc::new(rule)));
}

/// The member info for `user` on a presence channel, if they may join.
pub fn presence_member(channel: &str, user: Option<i64>) -> Option<Value> {
    let name = channel.strip_prefix("presence-")?;
    PRESENCE_RULES
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find_map(|(pattern, rule)| match_pattern(pattern, name).and_then(|params| rule(user, &params)))
}

/// Who's on a presence channel. With the Redis driver it covers every server.
pub async fn members(channel: &str) -> Vec<Value> {
    if redis_driver() {
        if let Ok(mut conn) = rustvel_redis::connection().await {
            let all: Vec<String> =
                rustvel_redis::cmd("HVALS").arg(presence_key(channel)).query_async(&mut conn).await.unwrap_or_default();
            return dedupe(all.iter().filter_map(|m| serde_json::from_str(m).ok()).collect());
        }
    }
    let members = MEMBERS.lock().unwrap_or_else(|e| e.into_inner());
    dedupe(members.as_ref().and_then(|m| m.get(channel)).map(|m| m.values().cloned().collect()).unwrap_or_default())
}

/// One entry per person, even with several tabs open.
fn dedupe(members: Vec<Value>) -> Vec<Value> {
    let mut seen = Vec::new();
    for member in members {
        if !seen.contains(&member) {
            seen.push(member);
        }
    }
    seen
}

fn presence_key(channel: &str) -> String {
    rustvel_redis::key(&format!("presence:{channel}"))
}

fn process_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| format!("{}-{}", std::process::id(), rustvel_core::time::unix()))
}

async fn add_member(channel: &str, socket: u64, member: &Value) {
    MEMBERS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(HashMap::new)
        .entry(channel.to_string())
        .or_default()
        .insert(socket, member.clone());
    if redis_driver() {
        if let Ok(mut conn) = rustvel_redis::connection().await {
            let _: Result<i64, _> = rustvel_redis::cmd("HSET")
                .arg(presence_key(channel))
                .arg(format!("{}:{socket}", process_id()))
                .arg(member.to_string())
                .query_async(&mut conn)
                .await;
        }
    }
}

/// Removes the socket; returns the member if this was their last socket on the channel.
async fn remove_member(channel: &str, socket: u64) -> Option<Value> {
    let gone = {
        let mut all = MEMBERS.lock().unwrap_or_else(|e| e.into_inner());
        let members = all.as_mut()?.get_mut(channel)?;
        let member = members.remove(&socket)?;
        (!members.values().any(|m| *m == member)).then_some(member)
    };
    if redis_driver() {
        if let Ok(mut conn) = rustvel_redis::connection().await {
            let _: Result<i64, _> = rustvel_redis::cmd("HDEL")
                .arg(presence_key(channel))
                .arg(format!("{}:{socket}", process_id()))
                .query_async(&mut conn)
                .await;
        }
    }
    gone
}

/// `orders.{id}` against `orders.42` → `{id: 42}`.
fn match_pattern(pattern: &str, name: &str) -> Option<HashMap<String, String>> {
    let (p, n): (Vec<&str>, Vec<&str>) = (pattern.split('.').collect(), name.split('.').collect());
    if p.len() != n.len() {
        return None;
    }
    let mut params = HashMap::new();
    for (a, b) in p.iter().zip(&n) {
        match a.strip_prefix('{').and_then(|x| x.strip_suffix('}')) {
            Some(key) => {
                params.insert(key.to_string(), b.to_string());
            }
            None if a == b => {}
            None => return None,
        }
    }
    Some(params)
}

/// Whether `user` may join `channel`.
pub fn authorize(channel: &str, user: Option<i64>) -> bool {
    if channel.starts_with("presence-") {
        return presence_member(channel, user).is_some();
    }
    let Some(name) = channel.strip_prefix("private-") else { return true };
    RULES
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|(pattern, rule)| match_pattern(pattern, name).is_some_and(|params| rule(user, &params)))
}

/// Starts a message to a channel.
pub fn to(channel: &str) -> Pending {
    Pending { channel: channel.to_string() }
}

pub struct Pending {
    channel: String,
}

impl Pending {
    /// Sends an event to everyone listening. Returns how many sockets in this process got it.
    pub async fn send(self, event: &str, data: impl Serialize) -> usize {
        let envelope = Envelope {
            channel: self.channel,
            event: event.to_string(),
            data: serde_json::to_value(data).unwrap_or(Value::Null),
            except: None,
        };
        publish(envelope).await
    }
}

async fn publish(envelope: Envelope) -> usize {
    if redis_driver() {
        if let Err(err) = publish_redis(&envelope).await {
            tracing::error!("broadcast: redis: {err}");
        }
        // Delivered when it comes back from Redis, like on every other server.
        return 0;
    }
    local().send(Arc::new(envelope)).unwrap_or(0)
}

fn redis_driver() -> bool {
    rustvel_core::config::get_or("broadcasting.driver", "memory".to_string()) == "redis"
}

fn redis_channel() -> String {
    rustvel_redis::key("broadcasting")
}

async fn publish_redis(envelope: &Envelope) -> Result<(), rustvel_redis::RedisError> {
    let mut conn = rustvel_redis::connection().await?;
    rustvel_redis::cmd("PUBLISH")
        .arg(redis_channel())
        .arg(serde_json::to_string(envelope).unwrap_or_default())
        .query_async::<i64>(&mut conn)
        .await?;
    Ok(())
}

/// With the Redis driver, one task per process relays messages from Redis to this process's sockets.
fn ensure_relay() {
    static STARTED: Mutex<bool> = Mutex::new(false);
    let mut started = STARTED.lock().unwrap_or_else(|e| e.into_inner());
    if *started || !redis_driver() {
        return;
    }
    *started = true;
    tokio::spawn(async {
        loop {
            if let Err(err) = relay().await {
                tracing::error!("broadcast: redis relay stopped: {err}; retrying in 1s");
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
    });
}

async fn relay() -> Result<(), redis::RedisError> {
    let url: String = rustvel_core::config::get_or("redis.url", "redis://127.0.0.1:6379".to_string());
    let mut pubsub = redis::Client::open(url)?.get_async_pubsub().await?;
    pubsub.subscribe(redis_channel()).await?;
    let mut messages = pubsub.on_message();
    while let Some(msg) = messages.next().await {
        let text: String = msg.get_payload()?;
        if let Ok(envelope) = serde_json::from_str::<Envelope>(&text) {
            let _ = local().send(Arc::new(envelope));
        }
    }
    Ok(())
}

/// Runs one browser's connection: it subscribes and unsubscribes with `{"subscribe": "chat"}` and
/// `{"unsubscribe": "chat"}`, whispers with `{"whisper": "typing", "channel": "private-chat", "data": {...}}`, and gets
/// `{channel, event, data}` for every message on its channels. `user` is the signed-in user's id, checked against
/// the channel rules.
pub async fn serve(socket: WebSocket, user: Option<i64>) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let me = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tag = Some(format!("{}:{me}", process_id()));
    ensure_relay();
    let (mut tx, mut rx) = socket.split();
    let mut feed = local().subscribe();
    let mut joined: HashSet<String> = HashSet::new();

    loop {
        tokio::select! {
            incoming = rx.next() => {
                let Some(Ok(message)) = incoming else { break };
                let Message::Text(text) = message else { continue };
                let Ok(request) = serde_json::from_str::<Value>(&text) else { continue };
                let reply = if let Some(name) = request["subscribe"].as_str() {
                    subscribe(name, user, me, &mut joined).await
                } else if let Some(name) = request["unsubscribe"].as_str() {
                    leave(name, me, &mut joined).await;
                    json!({ "event": "unsubscribed", "channel": name })
                } else if let (Some(event), Some(name)) = (request["whisper"].as_str(), request["channel"].as_str()) {
                    if joined.contains(name) && (name.starts_with("private-") || name.starts_with("presence-")) {
                        let clean: String = event.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')).collect();
                        publish(Envelope {
                            channel: name.to_string(),
                            event: format!("client-{clean}"),
                            data: request["data"].clone(),
                            except: tag.clone(),
                        })
                        .await;
                    }
                    continue;
                } else if request["ping"].is_boolean() {
                    json!({ "event": "pong" })
                } else {
                    continue;
                };
                if tx.send(Message::Text(reply.to_string().into())).await.is_err() {
                    break;
                }
            }
            published = feed.recv() => {
                match published {
                    Ok(envelope) if joined.contains(&envelope.channel) && envelope.except != tag => {
                        let text = json!({ "channel": envelope.channel, "event": envelope.event, "data": envelope.data }).to_string();
                        if tx.send(Message::Text(text.into())).await.is_err() {
                            break;
                        }
                    }
                    Ok(_) => {}
                    Err(bus::error::RecvError::Lagged(missed)) => tracing::warn!("a socket fell behind and missed {missed} messages"),
                    Err(bus::error::RecvError::Closed) => break,
                }
            }
        }
    }

    for name in joined.clone() {
        leave(&name, me, &mut joined).await;
    }
}

async fn subscribe(name: &str, user: Option<i64>, me: u64, joined: &mut HashSet<String>) -> Value {
    if !authorize(name, user) {
        return json!({ "event": "subscription_error", "channel": name, "data": { "status": 403 } });
    }
    if !joined.insert(name.to_string()) || !name.starts_with("presence-") {
        return json!({ "event": "subscribed", "channel": name });
    }
    let member = presence_member(name, user).unwrap_or(Value::Null);
    let already_here = members(name).await.contains(&member);
    add_member(name, me, &member).await;
    if !already_here {
        publish(Envelope {
            channel: name.into(),
            event: "member_added".into(),
            data: member.clone(),
            except: Some(format!("{}:{me}", process_id())),
        })
        .await;
    }
    json!({ "event": "subscribed", "channel": name, "data": { "members": members(name).await, "me": member } })
}

async fn leave(name: &str, me: u64, joined: &mut HashSet<String>) {
    if !joined.remove(name) || !name.starts_with("presence-") {
        return;
    }
    if let Some(member) = remove_member(name, me).await {
        publish(Envelope {
            channel: name.into(),
            event: "member_removed".into(),
            data: member,
            except: Some(format!("{}:{me}", process_id())),
        })
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_channel_rules() {
        channel("orders.{id}", |user, params| user == Some(7) && params.get("id").map(String::as_str) == Some("42"));
        assert!(authorize("news", None), "public channels are open");
        assert!(authorize("private-orders.42", Some(7)));
        assert!(!authorize("private-orders.42", Some(8)));
        assert!(!authorize("private-orders.42", None));
        assert!(!authorize("private-orders.42.items", Some(7)));
        assert!(!authorize("private-unknown", Some(7)), "no rule, no entry");
    }
}
