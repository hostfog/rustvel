//! Notifications: one message sent over several channels — mail, the database, SMS, Slack and broadcasting.
//!
//! ```ignore
//! pub struct InvoicePaid { pub amount: i64 }
//!
//! impl Notification for InvoicePaid {
//!     fn via(&self) -> Vec<Channel> { vec![Channel::Mail, Channel::Database, Channel::Sms] }
//!     fn to_mail(&self) -> Option<Message> { Some(Message::new().subject("Invoice paid").text("Thanks!")) }
//!     fn to_database(&self) -> Option<Value> { Some(json!({ "amount": self.amount })) }
//!     fn to_sms(&self) -> Option<Sms> { Some(Sms::new(format!("Paid: ${}", self.amount))) }
//! }
//!
//! notify(&user, &InvoicePaid { amount: 500 }).await?;
//! ```
//!
//! `config/services.toml` holds the SMS and Slack settings:
//!
//! ```toml
//! sms = "${SMS_DRIVER:log}"         # twilio, vonage, log, or array (kept in memory, for tests)
//!
//! [twilio]
//! sid = "${TWILIO_SID:}"
//! token = "${TWILIO_TOKEN:}"
//! from = "${TWILIO_FROM:}"
//!
//! [vonage]
//! key = "${VONAGE_KEY:}"
//! secret = "${VONAGE_SECRET:}"
//! from = "${VONAGE_FROM:}"
//! ```

use std::sync::Mutex;

use rustvel_db::{table, Migration, Schema};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{Error, Message};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Mail,
    /// A row in the `notifications` table, for an in-app list.
    Database,
    /// A text message, through Twilio or Vonage.
    Sms,
    /// A post to a Slack incoming webhook.
    Slack,
    /// A websocket event on the notifiable's private channel.
    Broadcast,
}

/// A text message.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sms {
    pub to: String,
    pub from: Option<String>,
    pub body: String,
}

impl Sms {
    pub fn new(body: impl Into<String>) -> Self {
        Self { body: body.into(), ..Self::default() }
    }

    pub fn from(mut self, number: impl Into<String>) -> Self {
        self.from = Some(number.into());
        self
    }
}

/// A Slack message. `blocks` takes Block Kit JSON when plain text isn't enough.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Slack {
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocks: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon_emoji: Option<String>,
}

impl Slack {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    pub fn blocks(mut self, blocks: Value) -> Self {
        self.blocks = Some(blocks);
        self
    }

    pub fn username(mut self, name: impl Into<String>) -> Self {
        self.username = Some(name.into());
        self
    }

    pub fn icon(mut self, emoji: impl Into<String>) -> Self {
        self.icon_emoji = Some(emoji.into());
        self
    }
}

pub trait Notification: Send + Sync {
    fn via(&self) -> Vec<Channel>;

    fn to_mail(&self) -> Option<Message> {
        None
    }

    fn to_database(&self) -> Option<Value> {
        None
    }

    fn to_sms(&self) -> Option<Sms> {
        None
    }

    fn to_slack(&self) -> Option<Slack> {
        None
    }

    /// The data sent over the websocket; defaults to the database data.
    fn to_broadcast(&self) -> Option<Value> {
        self.to_database()
    }

    /// The name stored with database notifications.
    fn kind(&self) -> String {
        let full = std::any::type_name::<Self>();
        full.rsplit("::").next().unwrap_or(full).to_string()
    }
}

/// Something that can be notified, usually a user.
pub trait Notifiable: Send + Sync {
    fn notification_id(&self) -> i64;

    fn notification_type(&self) -> &'static str {
        "user"
    }

    fn route_mail(&self) -> Option<String> {
        None
    }

    /// A phone number, in E.164 form: `+447700900123`.
    fn route_sms(&self) -> Option<String> {
        None
    }

    /// A Slack incoming-webhook URL.
    fn route_slack(&self) -> Option<String> {
        None
    }

    /// The private channel broadcast notifications go to: `users.7` for a user.
    fn route_broadcast(&self) -> String {
        format!("{}s.{}", self.notification_type(), self.notification_id())
    }
}

pub async fn notify(to: &impl Notifiable, notification: &impl Notification) -> Result<(), Error> {
    for channel in notification.via() {
        match channel {
            Channel::Mail => {
                let (Some(address), Some(mut message)) = (to.route_mail(), notification.to_mail()) else { continue };
                message.to.push(address);
                crate::send(message).await?;
            }
            Channel::Database => {
                let Some(data) = notification.to_database() else { continue };
                table("notifications")
                    .insert(json!({
                        "type": notification.kind(),
                        "notifiable_type": to.notification_type(),
                        "notifiable_id": to.notification_id(),
                        "data": data.to_string(),
                        "created_at": rustvel_core::time::now(),
                    }))
                    .await?;
            }
            Channel::Sms => {
                let (Some(number), Some(mut sms)) = (to.route_sms(), notification.to_sms()) else { continue };
                sms.to = number;
                send_sms(sms).await?;
            }
            Channel::Slack => {
                let (Some(webhook), Some(slack)) = (to.route_slack(), notification.to_slack()) else { continue };
                send_slack(&webhook, &slack).await?;
            }
            Channel::Broadcast => {
                let Some(data) = notification.to_broadcast() else { continue };
                rustvel_broadcast::to(&format!("private-{}", to.route_broadcast()))
                    .send("notification", json!({ "type": notification.kind(), "data": data }))
                    .await;
            }
        }
    }
    Ok(())
}

fn service(key: &str, default: &str) -> String {
    rustvel_core::config::get_or(&format!("services.{key}"), default.to_string())
}

fn form(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", rustvel_storage::aws_encode(k, false), rustvel_storage::aws_encode(v, false)))
        .collect::<Vec<_>>()
        .join("&")
}

static SENT_SMS: Mutex<Vec<Sms>> = Mutex::new(Vec::new());

/// Texts sent with the `array` SMS driver, for tests.
pub fn sent_sms() -> Vec<Sms> {
    SENT_SMS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Sends a text with the driver in `services.sms`.
pub async fn send_sms(mut sms: Sms) -> Result<(), Error> {
    let driver = service("sms", "log");
    if sms.from.is_none() && (driver == "twilio" || driver == "vonage") {
        sms.from = Some(service(&format!("{driver}.from"), ""));
    }
    let from = sms.from.clone().unwrap_or_default();
    let client = reqwest::Client::new();
    let res = match driver.as_str() {
        "array" => {
            SENT_SMS.lock().unwrap_or_else(|e| e.into_inner()).push(sms);
            return Ok(());
        }
        "twilio" => {
            let sid = service("twilio.sid", "");
            let base = service("twilio.endpoint", "https://api.twilio.com");
            client
                .post(format!("{base}/2010-04-01/Accounts/{sid}/Messages.json"))
                .basic_auth(&sid, Some(service("twilio.token", "")))
                .header("content-type", "application/x-www-form-urlencoded")
                .body(form(&[("To", &sms.to), ("From", &from), ("Body", &sms.body)]))
                .send()
                .await?
        }
        "vonage" => {
            let base = service("vonage.endpoint", "https://rest.nexmo.com");
            let (key, secret) = (service("vonage.key", ""), service("vonage.secret", ""));
            client
                .post(format!("{base}/sms/json"))
                .header("content-type", "application/x-www-form-urlencoded")
                .body(form(&[
                    ("api_key", &key),
                    ("api_secret", &secret),
                    ("to", &sms.to),
                    ("from", &from),
                    ("text", &sms.body),
                ]))
                .send()
                .await?
        }
        _ => {
            tracing::info!("sms to {}: {}", sms.to, sms.body);
            return Ok(());
        }
    };
    let status = res.status();
    if !status.is_success() {
        return Err(format!("{driver} answered {status}: {}", res.text().await.unwrap_or_default()).into());
    }
    Ok(())
}

/// Posts a message to a Slack incoming webhook.
pub async fn send_slack(webhook: &str, message: &Slack) -> Result<(), Error> {
    let res = reqwest::Client::new()
        .post(webhook)
        .header("content-type", "application/json")
        .body(serde_json::to_string(message)?)
        .send()
        .await?;
    let status = res.status();
    if !status.is_success() {
        return Err(format!("Slack answered {status}: {}", res.text().await.unwrap_or_default()).into());
    }
    Ok(())
}

/// A row of the `notifications` table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseNotification {
    pub id: i64,
    #[serde(rename = "type")]
    pub kind: String,
    pub data: Value,
    pub read_at: Option<String>,
    pub created_at: Option<String>,
}

impl DatabaseNotification {
    pub fn is_read(&self) -> bool {
        self.read_at.is_some()
    }
}

async fn list(to: &impl Notifiable, unread_only: bool) -> rustvel_db::Result<Vec<DatabaseNotification>> {
    let rows = table("notifications")
        .where_("notifiable_type", to.notification_type())
        .where_("notifiable_id", to.notification_id())
        .when(unread_only, |q| q.where_null("read_at"))
        .order_by("id", "desc")
        .get()
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| DatabaseNotification {
            id: row["id"].as_i64().unwrap_or(0),
            kind: row["type"].as_str().unwrap_or("").to_string(),
            data: row["data"].as_str().and_then(|d| serde_json::from_str(d).ok()).unwrap_or(Value::Null),
            read_at: row["read_at"].as_str().map(str::to_string),
            created_at: row["created_at"].as_str().map(str::to_string),
        })
        .collect())
}

/// Newest first.
pub async fn notifications(to: &impl Notifiable) -> rustvel_db::Result<Vec<DatabaseNotification>> {
    list(to, false).await
}

pub async fn unread_notifications(to: &impl Notifiable) -> rustvel_db::Result<Vec<DatabaseNotification>> {
    list(to, true).await
}

/// Marks one notification read. Scoped to its owner, so a user can't mark someone else's.
pub async fn mark_as_read(to: &impl Notifiable, id: i64) -> rustvel_db::Result<u64> {
    table("notifications")
        .where_("id", id)
        .where_("notifiable_type", to.notification_type())
        .where_("notifiable_id", to.notification_id())
        .where_null("read_at")
        .update(json!({ "read_at": rustvel_core::time::now() }))
        .await
}

pub async fn mark_all_as_read(to: &impl Notifiable) -> rustvel_db::Result<u64> {
    table("notifications")
        .where_("notifiable_type", to.notification_type())
        .where_("notifiable_id", to.notification_id())
        .where_null("read_at")
        .update(json!({ "read_at": rustvel_core::time::now() }))
        .await
}

/// The `notifications` table. Add `Box::new(mail::NotificationsTable)` to your migrations.
pub struct NotificationsTable;

impl Migration for NotificationsTable {
    fn name(&self) -> &'static str {
        "0001_01_01_000003_create_notifications_table"
    }

    fn up(&self, s: &mut Schema) {
        s.create("notifications", |t| {
            t.id();
            t.string("type", 150);
            t.string("notifiable_type", 100);
            t.big_integer("notifiable_id");
            t.text("data");
            t.datetime("read_at").nullable();
            t.datetime("created_at").nullable();
            t.index(&["notifiable_type", "notifiable_id"]);
        });
    }

    fn down(&self, s: &mut Schema) {
        s.drop_if_exists("notifications");
    }
}
