//! Mail and notifications.
//!
//! `config/mail.toml`:
//!
//! ```toml
//! mailer = "${MAIL_MAILER:log}"     # smtp, mailgun, postmark, resend, ses, log, or array (kept in memory, for tests)
//! host = "${MAIL_HOST:127.0.0.1}"
//! port = "${MAIL_PORT:587}"
//! username = "${MAIL_USERNAME:}"
//! password = "${MAIL_PASSWORD:}"
//! encryption = "starttls"           # starttls, tls or none
//! from_address = "${MAIL_FROM_ADDRESS:hello@example.com}"
//! from_name = "${APP_NAME:Rustvel}"
//!
//! [mailgun]
//! domain = "${MAILGUN_DOMAIN:}"
//! secret = "${MAILGUN_SECRET:}"
//! endpoint = "api.mailgun.net"      # api.eu.mailgun.net in the EU
//!
//! [postmark]
//! token = "${POSTMARK_TOKEN:}"
//!
//! [resend]
//! key = "${RESEND_KEY:}"
//!
//! [ses]
//! key = "${AWS_ACCESS_KEY_ID:}"
//! secret = "${AWS_SECRET_ACCESS_KEY:}"
//! region = "${AWS_DEFAULT_REGION:us-east-1}"
//! ```
//!
//! ```ignore
//! pub struct Welcome { name: String }
//!
//! impl Mailable for Welcome {
//!     fn build(&self) -> Message {
//!         Message::new().subject("Welcome!").html(view::render("emails.welcome", context! { name => self.name })?)
//!     }
//! }
//!
//! mail::to("param@example.com").send(&Welcome { name: "Param".into() }).await?;
//! ```
//!
//! Markdown mail gets a clean HTML layout and keeps the Markdown as the plain-text part:
//!
//! ```ignore
//! Message::new()
//!     .subject("Your invoice")
//!     .markdown("# Thanks, Param\n\nYour invoice is attached.\n\n[View it](https://example.com/invoices/7 \"button\")")
//!     .attach("invoice.pdf", pdf_bytes)
//! ```

mod drivers;
mod markdown;
mod notify;

use std::sync::Mutex;

use lettre::message::{header::ContentType, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};
use serde::{Deserialize, Serialize};

pub use markdown::markdown_to_html;
pub use notify::{
    mark_all_as_read, mark_as_read, notifications, notify, send_slack, send_sms, sent_sms, unread_notifications,
    Channel, DatabaseNotification, Notifiable, Notification, NotificationsTable, Slack, Sms,
};

pub type Error = Box<dyn std::error::Error + Send + Sync>;

/// A file sent with a mail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub content_type: String,
    #[serde(with = "base64_bytes")]
    pub data: Vec<u8>,
}

mod base64_bytes {
    use base64::Engine;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(data: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(data))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(d)?;
        base64::engine::general_purpose::STANDARD.decode(text).map_err(serde::de::Error::custom)
    }
}

/// An email, built up by a [`Mailable`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub from: Option<String>,
    pub reply_to: Option<String>,
    pub subject: String,
    pub text: Option<String>,
    pub html: Option<String>,
    pub attachments: Vec<Attachment>,
}

impl Message {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = subject.into();
        self
    }

    pub fn text(mut self, body: impl Into<String>) -> Self {
        self.text = Some(body.into());
        self
    }

    pub fn html(mut self, body: impl Into<String>) -> Self {
        self.html = Some(body.into());
        self
    }

    /// `"Name <address>"` or just an address. Defaults to `mail.from_address`.
    pub fn from(mut self, from: impl Into<String>) -> Self {
        self.from = Some(from.into());
        self
    }

    pub fn reply_to(mut self, address: impl Into<String>) -> Self {
        self.reply_to = Some(address.into());
        self
    }

    /// The body as Markdown: the HTML part is rendered in the mail layout, the text part is the Markdown itself.
    pub fn markdown(mut self, body: impl Into<String>) -> Self {
        let body = body.into();
        self.html = Some(markdown::layout(&self.subject, &markdown_to_html(&body)));
        self.text = Some(body);
        self
    }

    /// Attaches a file; its type is guessed from the name.
    pub fn attach(self, name: impl Into<String>, data: impl Into<Vec<u8>>) -> Self {
        let name = name.into();
        let content_type = content_type_for(&name).to_string();
        self.attach_as(name, content_type, data)
    }

    pub fn attach_as(
        mut self,
        name: impl Into<String>,
        content_type: impl Into<String>,
        data: impl Into<Vec<u8>>,
    ) -> Self {
        self.attachments.push(Attachment { name: name.into(), content_type: content_type.into(), data: data.into() });
        self
    }
}

fn content_type_for(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "txt" => "text/plain",
        "csv" => "text/csv",
        "html" => "text/html",
        "json" => "application/json",
        "zip" => "application/zip",
        "ics" => "text/calendar",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        _ => "application/octet-stream",
    }
}

pub trait Mailable: Send + Sync {
    fn build(&self) -> Message;
}

impl Mailable for Message {
    fn build(&self) -> Message {
        self.clone()
    }
}

/// Starts a mail to one or more addresses.
pub fn to(address: impl Into<String>) -> PendingMail {
    PendingMail { to: vec![address.into()], cc: Vec::new(), bcc: Vec::new() }
}

pub struct PendingMail {
    to: Vec<String>,
    cc: Vec<String>,
    bcc: Vec<String>,
}

impl PendingMail {
    pub fn and(mut self, address: impl Into<String>) -> Self {
        self.to.push(address.into());
        self
    }

    pub fn cc(mut self, address: impl Into<String>) -> Self {
        self.cc.push(address.into());
        self
    }

    pub fn bcc(mut self, address: impl Into<String>) -> Self {
        self.bcc.push(address.into());
        self
    }

    pub async fn send(self, mailable: &impl Mailable) -> Result<(), Error> {
        send(self.address(mailable)).await
    }

    /// Sends it from the queue instead of now.
    pub async fn queue(self, mailable: &impl Mailable) -> Result<(), Error> {
        use rustvel_queue::Dispatch;
        rustvel_queue::register::<SendQueuedMail>();
        SendQueuedMail(self.address(mailable)).dispatch().await
    }

    fn address(self, mailable: &impl Mailable) -> Message {
        let mut message = mailable.build();
        message.to.extend(self.to);
        message.cc.extend(self.cc);
        message.bcc.extend(self.bcc);
        message
    }
}

/// The job behind [`PendingMail::queue`].
#[derive(Serialize, Deserialize)]
pub struct SendQueuedMail(pub Message);

impl rustvel_queue::Job for SendQueuedMail {
    const NAME: &'static str = "rustvel.send_mail";

    async fn handle(self) -> rustvel_queue::JobResult {
        send(self.0).await
    }
}

static SENT: Mutex<Vec<Message>> = Mutex::new(Vec::new());

/// Mail sent with the `array` mailer, for tests.
pub fn sent() -> Vec<Message> {
    SENT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

pub fn clear_sent() {
    SENT.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

static FAKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// From now on mail is kept in memory instead of sent, whatever the mailer. For tests.
pub fn fake() {
    FAKED.store(true, std::sync::atomic::Ordering::SeqCst);
    clear_sent();
}

/// Asserts a mail went to `address`.
#[track_caller]
pub fn assert_sent_to(address: &str) {
    let sent = sent();
    assert!(
        sent.iter().any(|m| m.to.iter().chain(&m.cc).chain(&m.bcc).any(|a| a.contains(address))),
        "no mail was sent to {address}; sent: {:?}",
        sent.iter().map(|m| (&m.to, &m.subject)).collect::<Vec<_>>()
    );
}

/// Asserts a sent mail matches: `mail::assert_sent(|m| m.subject == "Welcome")`.
#[track_caller]
pub fn assert_sent(check: impl Fn(&Message) -> bool) {
    assert!(sent().iter().any(check), "no sent mail matched");
}

#[track_caller]
pub fn assert_nothing_sent() {
    let sent = sent();
    assert!(sent.is_empty(), "{} mails were sent", sent.len());
}

fn config(key: &str, default: &str) -> String {
    rustvel_core::config::get_or(&format!("mail.{key}"), default.to_string())
}

fn default_from() -> String {
    let address = config("from_address", "hello@example.com");
    match config("from_name", "") {
        name if name.is_empty() => address,
        name => format!("{name} <{address}>"),
    }
}

static LISTENERS: std::sync::RwLock<Vec<fn(&Message)>> = std::sync::RwLock::new(Vec::new());

/// Calls `f` with every mail about to be sent. For logging and the inspector.
pub fn listen(f: fn(&Message)) {
    LISTENERS.write().unwrap_or_else(|e| e.into_inner()).push(f);
}

/// Sends a built message with the configured mailer.
pub async fn send(mut message: Message) -> Result<(), Error> {
    if message.to.is_empty() {
        return Err("a mail needs at least one recipient".into());
    }
    message.from.get_or_insert_with(default_from);
    LISTENERS.read().unwrap_or_else(|e| e.into_inner()).iter().for_each(|f| f(&message));
    let mailer =
        if FAKED.load(std::sync::atomic::Ordering::SeqCst) { "array".to_string() } else { config("mailer", "log") };
    match mailer.as_str() {
        "array" => {
            SENT.lock().unwrap_or_else(|e| e.into_inner()).push(message);
            Ok(())
        }
        "smtp" => smtp(message).await,
        "mailgun" => drivers::mailgun(&message, mime(&message)?).await,
        "postmark" => drivers::postmark(&message).await,
        "resend" => drivers::resend(&message).await,
        "ses" => drivers::ses(&message, mime(&message)?).await,
        _ => {
            tracing::info!(
                "mail to {} — {}\n{}",
                message.to.join(", "),
                message.subject,
                message.text.as_deref().or(message.html.as_deref()).unwrap_or("")
            );
            Ok(())
        }
    }
}

/// The message as a lettre email, ready for SMTP or as raw MIME.
fn build(message: &Message) -> Result<lettre::Message, Error> {
    let parse = |a: &str| a.parse::<Mailbox>().map_err(|e| format!("`{a}` isn't an email address: {e}"));
    let mut builder =
        lettre::Message::builder().from(parse(message.from.as_deref().unwrap_or_default())?).subject(&message.subject);
    for a in &message.to {
        builder = builder.to(parse(a)?);
    }
    for a in &message.cc {
        builder = builder.cc(parse(a)?);
    }
    for a in &message.bcc {
        builder = builder.bcc(parse(a)?);
    }
    if let Some(r) = &message.reply_to {
        builder = builder.reply_to(parse(r)?);
    }
    let html_part = |html: &String| SinglePart::builder().header(ContentType::TEXT_HTML).body(html.clone());
    let body = match (&message.text, &message.html) {
        (Some(text), Some(html)) => MultiPart::alternative_plain_html(text.clone(), html.clone()),
        (None, Some(html)) => MultiPart::mixed().singlepart(html_part(html)),
        (text, None) => MultiPart::mixed().singlepart(SinglePart::plain(text.clone().unwrap_or_default())),
    };
    if message.attachments.is_empty() {
        return Ok(match (&message.text, &message.html) {
            (Some(_), Some(_)) => builder.multipart(body)?,
            (None, Some(html)) => builder.singlepart(html_part(html))?,
            (text, None) => builder.singlepart(SinglePart::plain(text.clone().unwrap_or_default()))?,
        });
    }
    let mut mixed = MultiPart::mixed().multipart(body);
    for file in &message.attachments {
        let kind = ContentType::parse(&file.content_type).unwrap_or(ContentType::parse("application/octet-stream")?);
        mixed = mixed.singlepart(lettre::message::Attachment::new(file.name.clone()).body(file.data.clone(), kind));
    }
    Ok(builder.multipart(mixed)?)
}

fn mime(message: &Message) -> Result<Vec<u8>, Error> {
    Ok(build(message)?.formatted())
}

async fn smtp(message: Message) -> Result<(), Error> {
    let email = build(&message)?;

    let host = config("host", "127.0.0.1");
    let port: u16 = rustvel_core::config::get_or("mail.port", 587);
    let mut transport = match config("encryption", "starttls").as_str() {
        "tls" => AsyncSmtpTransport::<Tokio1Executor>::relay(&host)?,
        "none" => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&host),
        _ => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&host)?,
    }
    .port(port);
    let user = config("username", "");
    if !user.is_empty() {
        transport = transport.credentials(Credentials::new(user, config("password", "")));
    }
    transport.build().send(email).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Config is global, so the tests take turns.
    static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    struct Welcome(&'static str);

    impl Mailable for Welcome {
        fn build(&self) -> Message {
            Message::new().subject(format!("Welcome, {}", self.0)).text("Hello").html("<p>Hello</p>")
        }
    }

    #[tokio::test]
    async fn array_mailer_keeps_mail() {
        let _turn = SERIAL.lock().await;
        rustvel_core::config::set(rustvel_core::Config::from_sections([(
            "mail",
            "mailer = \"array\"\nfrom_address = \"team@rustvel.dev\"\nfrom_name = \"Rustvel\"",
        )]));
        clear_sent();
        to("param@example.com").cc("boss@example.com").send(&Welcome("Param")).await.unwrap();
        let sent = sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].subject, "Welcome, Param");
        assert_eq!(sent[0].from.as_deref(), Some("Rustvel <team@rustvel.dev>"));
        assert_eq!(sent[0].cc, ["boss@example.com"]);
        assert!(send(Message::new()).await.is_err());
    }

    use std::sync::Mutex as StdMutex;

    /// Requests the fake API server saw: (path, headers, body).
    static SEEN: StdMutex<Vec<(String, String, String)>> = StdMutex::new(Vec::new());

    async fn fake_api() -> String {
        use axum::{body::Bytes, http::HeaderMap, http::Uri, routing::post, Router};
        let app = Router::new().fallback(post(|uri: Uri, headers: HeaderMap, body: Bytes| async move {
            let headers = format!("{headers:?}").to_lowercase();
            SEEN.lock().unwrap().push((uri.path().to_string(), headers, String::from_utf8_lossy(&body).into_owned()));
            "{}"
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    fn seen(path_part: &str) -> (String, String, String) {
        SEEN.lock().unwrap().iter().rev().find(|(p, _, _)| p.contains(path_part)).cloned().expect(path_part)
    }

    struct Param;

    impl Notifiable for Param {
        fn notification_id(&self) -> i64 {
            7
        }
        fn route_sms(&self) -> Option<String> {
            Some("+447700900123".into())
        }
        fn route_slack(&self) -> Option<String> {
            Some(format!("{}/slack/hook", rustvel_core::config::get_or("services.base", String::new())))
        }
    }

    struct Shipped;

    impl Notification for Shipped {
        fn via(&self) -> Vec<Channel> {
            vec![Channel::Database, Channel::Sms, Channel::Slack]
        }
        fn to_database(&self) -> Option<serde_json::Value> {
            Some(serde_json::json!({ "order": 42 }))
        }
        fn to_sms(&self) -> Option<Sms> {
            Some(Sms::new("Order 42 shipped"))
        }
        fn to_slack(&self) -> Option<Slack> {
            Some(Slack::new("Order *42* shipped").icon(":package:"))
        }
    }

    #[tokio::test]
    async fn drivers_markdown_attachments_and_notifications() {
        let _turn = SERIAL.lock().await;
        let base = fake_api().await;
        let config = |mailer: &str| {
            rustvel_core::config::set(rustvel_core::Config::from_sections([
                (
                    "mail",
                    format!(
                        "mailer = \"{mailer}\"\nfrom_address = \"team@rustvel.dev\"\n[mailgun]\ndomain = \"mg.rustvel.dev\"\nsecret = \"key-1\"\nendpoint = \"{base}\"\n[postmark]\ntoken = \"pm-1\"\nendpoint = \"{base}\"\n[resend]\nkey = \"re_1\"\nendpoint = \"{base}\"\n[ses]\nkey = \"AK\"\nsecret = \"SK\"\nregion = \"eu-west-2\"\nendpoint = \"{base}\""
                    )
                    .as_str(),
                ),
                ("app", "name = \"Hfog\""),
                ("services", format!("sms = \"twilio\"\nbase = \"{base}\"\n[twilio]\nsid = \"AC1\"\ntoken = \"t\"\nfrom = \"+15550001\"\nendpoint = \"{base}\"").as_str()),
                ("queue", "driver = \"sync\""),
            ]));
        };
        config("mailgun");
        let invoice = Message::new()
            .subject("Invoice")
            .markdown("# Thanks\n\n[View it](https://hfog.test/i/7 \"button\")")
            .attach("invoice.pdf", b"%PDF-1.4 fake".to_vec());
        assert!(invoice.html.as_deref().unwrap().contains(">Hfog</a>"), "the layout names the app");
        assert!(invoice.html.as_deref().unwrap().contains("<h1>Thanks</h1>"));
        assert!(invoice.html.as_deref().unwrap().contains("display:inline-block"), "button link");
        assert_eq!(invoice.attachments[0].content_type, "application/pdf");

        to("param@example.com").bcc("audit@example.com").send(&invoice).await.unwrap();
        let (path, headers, body) = seen("messages.mime");
        assert_eq!(path, "/v3/mg.rustvel.dev/messages.mime");
        assert!(headers.contains("basic "));
        assert!(body.contains("param@example.com,audit@example.com"));
        assert!(body.contains("filename=\"invoice.pdf\"") && body.contains("Subject: Invoice"));

        config("postmark");
        to("param@example.com").send(&invoice).await.unwrap();
        let (_, headers, body) = seen("/email");
        assert!(headers.contains("pm-1"));
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(json["To"], "param@example.com");
        assert_eq!(json["Attachments"][0]["Name"], "invoice.pdf");

        config("resend");
        to("param@example.com").send(&invoice).await.unwrap();
        let (_, headers, body) = seen("/emails");
        assert!(headers.contains("bearer re_1"));
        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            (json["to"][0].as_str(), json["attachments"][0]["filename"].as_str()),
            (Some("param@example.com"), Some("invoice.pdf"))
        );

        config("ses");
        to("param@example.com").queue(&invoice).await.unwrap();
        let (path, headers, body) = seen("outbound-emails");
        assert_eq!(path, "/v2/email/outbound-emails");
        assert!(headers.contains("aws4-hmac-sha256 credential=ak/") && headers.contains("/eu-west-2/ses/aws4_request"));
        assert!(body.contains("\"Raw\"") && body.contains("\"ToAddresses\":[\"param@example.com\"]"), "{body}");

        rustvel_db::connect("sqlite::memory:").await.unwrap();
        rustvel_db::migrate::run(&[Box::new(NotificationsTable)]).await.unwrap();
        notify(&Param, &Shipped).await.unwrap();
        let (_, _, body) = seen("Messages.json");
        assert!(body.contains("To=%2B447700900123") && body.contains("From=%2B15550001"), "{body}");
        let (_, _, body) = seen("/slack/hook");
        assert!(body.contains(":package:"));

        let unread = unread_notifications(&Param).await.unwrap();
        assert_eq!(unread.len(), 1);
        assert_eq!(unread[0].data["order"], 42);
        assert_eq!(mark_as_read(&Param, unread[0].id).await.unwrap(), 1);
        assert!(unread_notifications(&Param).await.unwrap().is_empty());
        assert!(notifications(&Param).await.unwrap()[0].is_read());
    }
}
