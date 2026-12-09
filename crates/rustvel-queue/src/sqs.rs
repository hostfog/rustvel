//! Amazon SQS (and SQS-compatible services) as a queue driver.
//!
//! `config/queue.toml`:
//!
//! ```toml
//! driver = "sqs"
//! [sqs]
//! key = "${AWS_ACCESS_KEY_ID:}"
//! secret = "${AWS_SECRET_ACCESS_KEY:}"
//! region = "${AWS_DEFAULT_REGION:us-east-1}"
//! prefix = "${SQS_PREFIX:}"     # https://sqs.eu-west-2.amazonaws.com/123456789012 ; the queue name is added
//! ```

use std::sync::OnceLock;

use rustvel_core::time::DateTime;

use crate::BoxError;

fn get(key: &str, default: &str) -> String {
    rustvel_core::config::get_or(&format!("queue.sqs.{key}"), default.to_string())
}

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(reqwest::Client::new)
}

pub(crate) struct Message {
    pub(crate) body: String,
    pub(crate) receipt: String,
    pub(crate) receives: i64,
}

fn queue_url(queue: &str) -> String {
    format!("{}/{queue}", get("prefix", "").trim_end_matches('/'))
}

/// One SQS Query-API call, signed with Signature Version 4.
pub(crate) async fn call(url: &str, params: &[(&str, String)]) -> Result<String, BoxError> {
    let mut all: Vec<(String, String)> = params.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
    all.push(("Version".into(), "2012-11-05".into()));
    let body: String = all
        .iter()
        .map(|(k, v)| format!("{}={}", rustvel_storage::aws_encode(k, false), rustvel_storage::aws_encode(v, false)))
        .collect::<Vec<_>>()
        .join("&");
    let (scheme_host, path) = match url.split_once("://") {
        Some((scheme, rest)) => match rest.split_once('/') {
            Some((host, path)) => (format!("{scheme}://{host}"), format!("/{path}")),
            None => (url.to_string(), "/".to_string()),
        },
        None => return Err(format!("`{url}` isn't a URL").into()),
    };
    let host = scheme_host.split_once("://").map_or("", |(_, h)| h).to_string();
    let now = DateTime::now();
    let (stamp, _) = rustvel_storage::amz_date(&now);
    let payload = rustvel_storage::sha256(body.as_bytes());
    let headers = vec![
        ("content-type".to_string(), "application/x-www-form-urlencoded".to_string()),
        ("host".to_string(), host),
        ("x-amz-date".to_string(), stamp.clone()),
    ];
    let auth = rustvel_storage::sign_v4(
        &get("key", ""),
        &get("secret", ""),
        &get("region", "us-east-1"),
        "sqs",
        "POST",
        &path,
        "",
        &headers,
        &payload,
        &now,
    );
    let res = client()
        .post(format!("{scheme_host}{path}"))
        .header("content-type", "application/x-www-form-urlencoded")
        .header("x-amz-date", stamp)
        .header("authorization", auth)
        .body(body)
        .send()
        .await?;
    let status = res.status();
    let text = res.text().await?;
    if !status.is_success() {
        return Err(format!("SQS answered {status}: {}", text.chars().take(300).collect::<String>()).into());
    }
    Ok(text)
}

fn tag(xml: &str, name: &str) -> Option<String> {
    let start = xml.find(&format!("<{name}>"))? + name.len() + 2;
    let end = xml[start..].find(&format!("</{name}>"))? + start;
    Some(
        xml[start..end]
            .replace("&quot;", "\"")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&apos;", "'")
            .replace("&amp;", "&"),
    )
}

pub(crate) async fn send(queue: &str, body: &str, delay: u64) -> Result<(), BoxError> {
    call(
        &queue_url(queue),
        &[("Action", "SendMessage".into()), ("MessageBody", body.into()), ("DelaySeconds", delay.min(900).to_string())],
    )
    .await?;
    Ok(())
}

pub(crate) async fn receive(queue: &str, visibility: i64) -> Result<Option<Message>, BoxError> {
    let xml = call(
        &queue_url(queue),
        &[
            ("Action", "ReceiveMessage".into()),
            ("MaxNumberOfMessages", "1".into()),
            ("VisibilityTimeout", visibility.to_string()),
            ("AttributeName.1", "ApproximateReceiveCount".into()),
        ],
    )
    .await?;
    let Some(body) = tag(&xml, "Body") else { return Ok(None) };
    let receipt = tag(&xml, "ReceiptHandle").unwrap_or_default();
    let receives = xml
        .split("<Attribute>")
        .find(|a| a.contains("ApproximateReceiveCount"))
        .and_then(|a| tag(a, "Value"))
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    Ok(Some(Message { body, receipt, receives }))
}

pub(crate) async fn delete(queue: &str, receipt: &str) -> Result<(), BoxError> {
    call(&queue_url(queue), &[("Action", "DeleteMessage".into()), ("ReceiptHandle", receipt.into())]).await?;
    Ok(())
}

/// Hides a message for `seconds` before it's tried again.
pub(crate) async fn release(queue: &str, receipt: &str, seconds: i64) -> Result<(), BoxError> {
    call(
        &queue_url(queue),
        &[
            ("Action", "ChangeMessageVisibility".into()),
            ("ReceiptHandle", receipt.into()),
            ("VisibilityTimeout", seconds.max(0).to_string()),
        ],
    )
    .await?;
    Ok(())
}

/// Makes a queue. For tests and setup scripts; returns its URL.
pub async fn create_queue(endpoint: &str, name: &str) -> Result<String, BoxError> {
    let xml = call(endpoint, &[("Action", "CreateQueue".into()), ("QueueName", name.into())]).await?;
    tag(&xml, "QueueUrl").ok_or_else(|| "no QueueUrl in the reply".into())
}

pub(crate) async fn purge(queue: &str) -> Result<(), BoxError> {
    call(&queue_url(queue), &[("Action", "PurgeQueue".into())]).await?;
    Ok(())
}
