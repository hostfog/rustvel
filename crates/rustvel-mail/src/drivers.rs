//! Mail over HTTP APIs: Mailgun, Postmark, Resend and Amazon SES.

use std::sync::OnceLock;

use base64::Engine;
use serde_json::{json, Value};

use crate::{Error, Message};

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(reqwest::Client::new)
}

fn get(key: &str, default: &str) -> String {
    rustvel_core::config::get_or(&format!("mail.{key}"), default.to_string())
}

/// `api.mailgun.net` → `https://api.mailgun.net`; full URLs are kept (handy for tests).
fn base(endpoint: &str) -> String {
    if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
        endpoint.trim_end_matches('/').to_string()
    } else {
        format!("https://{}", endpoint.trim_end_matches('/'))
    }
}

async fn check(res: reqwest::Response, service: &str) -> Result<(), Error> {
    let status = res.status();
    if status.is_success() {
        return Ok(());
    }
    let body = res.text().await.unwrap_or_default();
    Err(format!("{service} answered {status}: {}", body.chars().take(300).collect::<String>()).into())
}

fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(data)
}

/// Mailgun's `messages.mime` endpoint takes the whole message as MIME.
pub(crate) async fn mailgun(message: &Message, mime: Vec<u8>) -> Result<(), Error> {
    let domain = get("mailgun.domain", "");
    let url = format!("{}/v3/{domain}/messages.mime", base(&get("mailgun.endpoint", "api.mailgun.net")));
    let recipients = message.to.iter().chain(&message.cc).chain(&message.bcc).cloned().collect::<Vec<_>>().join(",");

    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let boundary = format!("rustvel-{nanos:x}");
    let mut body = Vec::new();
    body.extend(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"to\"\r\n\r\n{recipients}\r\n").as_bytes(),
    );
    body.extend(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"message\"; filename=\"message.mime\"\r\nContent-Type: message/rfc822\r\n\r\n")
            .as_bytes(),
    );
    body.extend(mime);
    body.extend(format!("\r\n--{boundary}--\r\n").as_bytes());

    let res = client()
        .post(url)
        .basic_auth("api", Some(get("mailgun.secret", "")))
        .header("content-type", format!("multipart/form-data; boundary={boundary}"))
        .body(body)
        .send()
        .await?;
    check(res, "Mailgun").await
}

pub(crate) async fn postmark(message: &Message) -> Result<(), Error> {
    let mut payload = json!({
        "From": message.from,
        "To": message.to.join(","),
        "Subject": message.subject,
        "MessageStream": get("postmark.stream", "outbound"),
    });
    let mut set = |key: &str, value: Option<String>| {
        if let Some(value) = value.filter(|v| !v.is_empty()) {
            payload[key] = Value::String(value);
        }
    };
    set("Cc", Some(message.cc.join(",")));
    set("Bcc", Some(message.bcc.join(",")));
    set("ReplyTo", message.reply_to.clone());
    set("HtmlBody", message.html.clone());
    set("TextBody", message.text.clone());
    if !message.attachments.is_empty() {
        payload["Attachments"] = message
            .attachments
            .iter()
            .map(|a| json!({ "Name": a.name, "Content": b64(&a.data), "ContentType": a.content_type }))
            .collect();
    }
    let res = client()
        .post(format!("{}/email", base(&get("postmark.endpoint", "api.postmarkapp.com"))))
        .header("accept", "application/json")
        .header("x-postmark-server-token", get("postmark.token", ""))
        .header("content-type", "application/json")
        .body(payload.to_string())
        .send()
        .await?;
    check(res, "Postmark").await
}

pub(crate) async fn resend(message: &Message) -> Result<(), Error> {
    let mut payload = json!({
        "from": message.from,
        "to": message.to,
        "subject": message.subject,
    });
    if !message.cc.is_empty() {
        payload["cc"] = json!(message.cc);
    }
    if !message.bcc.is_empty() {
        payload["bcc"] = json!(message.bcc);
    }
    if let Some(reply_to) = &message.reply_to {
        payload["reply_to"] = json!(reply_to);
    }
    if let Some(html) = &message.html {
        payload["html"] = json!(html);
    }
    if let Some(text) = &message.text {
        payload["text"] = json!(text);
    }
    if !message.attachments.is_empty() {
        payload["attachments"] = message
            .attachments
            .iter()
            .map(|a| json!({ "filename": a.name, "content": b64(&a.data), "content_type": a.content_type }))
            .collect();
    }
    let res = client()
        .post(format!("{}/emails", base(&get("resend.endpoint", "api.resend.com"))))
        .bearer_auth(get("resend.key", ""))
        .header("content-type", "application/json")
        .body(payload.to_string())
        .send()
        .await?;
    check(res, "Resend").await
}

/// SES v2 `SendEmail` with the raw MIME message, signed with Signature Version 4. The MIME has no `Bcc` header
/// (it would show every recipient), so the recipients go in `Destination`, or Bcc addresses would get nothing.
pub(crate) async fn ses(message: &Message, mime: Vec<u8>) -> Result<(), Error> {
    let region = get("ses.region", "us-east-1");
    let endpoint = base(&get("ses.endpoint", &format!("email.{region}.amazonaws.com")));
    let host = endpoint.split_once("://").map_or("", |(_, h)| h).to_string();
    let path = "/v2/email/outbound-emails";
    let body = json!({
        "Destination": { "ToAddresses": message.to, "CcAddresses": message.cc, "BccAddresses": message.bcc },
        "Content": { "Raw": { "Data": b64(&mime) } },
    })
    .to_string();

    let now = rustvel_core::time::DateTime::now();
    let (stamp, _) = rustvel_storage::amz_date(&now);
    let headers = vec![
        ("content-type".to_string(), "application/json".to_string()),
        ("host".to_string(), host),
        ("x-amz-date".to_string(), stamp.clone()),
    ];
    let payload_hash = rustvel_storage::sha256(body.as_bytes());
    let auth = rustvel_storage::sign_v4(
        &get("ses.key", ""),
        &get("ses.secret", ""),
        &region,
        "ses",
        "POST",
        path,
        "",
        &headers,
        &payload_hash,
        &now,
    );
    let res = client()
        .post(format!("{endpoint}{path}"))
        .header("content-type", "application/json")
        .header("x-amz-date", stamp)
        .header("authorization", auth)
        .body(body)
        .send()
        .await?;
    check(res, "SES").await
}
